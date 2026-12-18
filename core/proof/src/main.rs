//! Phase 0 proof: capture this Mac's screen with libwebrtc and show it in a browser.
//!
//! This is a throwaway test program, not product code. It has no sign-in, no consent
//! dialog and no peer verification, so it listens on 127.0.0.1 only and must never be
//! exposed to a network. Its job is to answer one question: does the Rust core's
//! libwebrtc path interoperate with a browser, with H.264 and VP8, direct and relayed.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use libwebrtc::{
    MediaType,
    desktop_capturer::{DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions},
    native::yuv_helper,
    peer_connection_factory::native::PeerConnectionFactoryExt,
    prelude::*,
    video_source::native::NativeVideoSource,
};
use serde_json::{Value, json};
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_tungstenite::tungstenite::Message;

const PAGE: &str = include_str!("../web/index.html");
const MAX_WIDTH: u32 = 1920;
const FPS: u64 = 30;

#[derive(Clone, Debug)]
struct Config {
    port: u16,
    codec: String,
    relay_only: bool,
    turn_url: Option<String>,
    turn_user: String,
    turn_pass: String,
    list_sources: bool,
    hardware: bool,
}

fn parse_args() -> Result<Config> {
    let mut cfg = Config {
        port: 8477,
        codec: "h264".into(),
        relay_only: false,
        turn_url: None,
        turn_user: String::new(),
        turn_pass: String::new(),
        list_sources: false,
        hardware: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| anyhow!("{name} needs a value"));
        match arg.as_str() {
            "--port" => cfg.port = value("--port")?.parse()?,
            "--codec" => cfg.codec = value("--codec")?.to_lowercase(),
            "--relay-only" => cfg.relay_only = true,
            "--turn-url" => cfg.turn_url = Some(value("--turn-url")?),
            "--turn-user" => cfg.turn_user = value("--turn-user")?,
            "--turn-pass" => cfg.turn_pass = value("--turn-pass")?,
            "--list-sources" => cfg.list_sources = true,
            "--hardware" => cfg.hardware = true,
            other => bail!("unknown argument {other}"),
        }
    }
    if !matches!(cfg.codec.as_str(), "h264" | "vp8") {
        bail!("--codec must be h264 or vp8");
    }
    if cfg.relay_only && cfg.turn_url.is_none() {
        bail!("--relay-only needs --turn-url");
    }
    Ok(cfg)
}

/// Starts screen capture on its own thread and feeds frames into `source`.
fn spawn_capture(source: NativeVideoSource, stop: Arc<AtomicBool>, frames: Arc<AtomicU64>) {
    std::thread::spawn(move || {
        let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
        options.set_include_cursor(true);
        // The system picker needs a person to click; the proof must run unattended.
        options.set_sck_system_picker(false);
        let Some(mut capturer) = DesktopCapturer::new(options) else {
            eprintln!("capture: could not create a desktop capturer");
            return;
        };
        let sources = capturer.get_source_list();
        eprintln!("capture: {} source(s)", sources.len());
        let started = Instant::now();
        let failures = Arc::new(AtomicU64::new(0));
        let failures_cb = failures.clone();
        capturer.start_capture(sources.into_iter().next(), move |result| {
            let frame = match result {
                Ok(frame) => frame,
                Err(error) => {
                    if failures_cb.fetch_add(1, Ordering::Relaxed) == 0 {
                        eprintln!(
                            "capture: frame failed ({error:?}). Is Screen Recording allowed?"
                        );
                    }
                    return;
                }
            };
            let (width, height) = (frame.width(), frame.height());
            if width < 2 || height < 2 {
                return;
            }
            let mut i420 = I420Buffer::new(width as u32, height as u32);
            let (stride_y, stride_u, stride_v) = i420.strides();
            let (y, u, v) = i420.data_mut();
            // libwebrtc desktop frames are BGRA in memory, which libyuv calls ARGB.
            yuv_helper::argb_to_i420(
                frame.data(),
                frame.stride(),
                y,
                stride_y,
                u,
                stride_u,
                v,
                stride_v,
                width,
                height,
            );
            let buffer = if width as u32 > MAX_WIDTH {
                let scaled_h = (height as u32 * MAX_WIDTH / width as u32) & !1;
                i420.scale(MAX_WIDTH as i32, scaled_h as i32)
            } else {
                i420
            };
            let mut video_frame = VideoFrame::new(VideoRotation::VideoRotation0, buffer);
            video_frame.timestamp_us = started.elapsed().as_micros() as i64;
            source.capture_frame(&video_frame);
            if frames.fetch_add(1, Ordering::Relaxed) == 0 {
                eprintln!("capture: first frame {width}x{height}");
            }
        });
        let interval = Duration::from_micros(1_000_000 / FPS);
        while !stop.load(Ordering::Relaxed) {
            let tick = Instant::now();
            capturer.capture_frame();
            if let Some(rest) = interval.checked_sub(tick.elapsed()) {
                std::thread::sleep(rest);
            }
        }
    });
}

fn list_sources() {
    for (label, picker) in [("picker off", false), ("picker on", true)] {
        let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
        options.set_sck_system_picker(picker);
        match DesktopCapturer::new(options) {
            Some(capturer) => {
                let sources = capturer.get_source_list();
                println!("{label}: {} source(s)", sources.len());
                for source in sources {
                    println!("  {source}");
                }
            }
            None => println!("{label}: no capturer"),
        }
    }
}

enum Outgoing {
    Ice(Value),
    State(String),
}

async fn run_session(ws: tokio_tungstenite::WebSocketStream<TcpStream>, cfg: Config) -> Result<()> {
    let (mut tx, mut rx) = ws.split();
    let mut ice_servers = Vec::new();
    let mut browser_ice = Vec::new();
    if let Some(url) = &cfg.turn_url {
        ice_servers.push(IceServer {
            urls: vec![url.clone()],
            username: cfg.turn_user.clone(),
            password: cfg.turn_pass.clone(),
        });
        browser_ice
            .push(json!({"urls": [url], "username": cfg.turn_user, "credential": cfg.turn_pass}));
    }
    tx.send(Message::text(
        json!({"type": "config", "iceServers": browser_ice, "relayOnly": cfg.relay_only, "codec": cfg.codec})
            .to_string(),
    ))
    .await?;

    let factory = PeerConnectionFactory::default();
    let mut rtc = RtcConfiguration::default();
    rtc.ice_servers = ice_servers;
    if cfg.relay_only {
        rtc.ice_transport_type = IceTransportsType::Relay;
    }
    let pc = factory
        .create_peer_connection(rtc)
        .map_err(|e| anyhow!("peer connection: {e:?}"))?;

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Outgoing>();
    let ice_tx = out_tx.clone();
    pc.on_ice_candidate(Some(Box::new(move |candidate| {
        let _ = ice_tx.send(Outgoing::Ice(json!({
            "type": "ice",
            "candidate": candidate.candidate(),
            "sdpMid": candidate.sdp_mid(),
            "sdpMLineIndex": candidate.sdp_mline_index(),
        })));
    })));
    let state_tx = out_tx.clone();
    pc.on_connection_state_change(Some(Box::new(move |state| {
        let _ = state_tx.send(Outgoing::State(format!("{state:?}")));
    })));

    let source = NativeVideoSource::new(
        VideoResolution {
            width: 1920,
            height: 1080,
        },
        true,
    );
    let track = factory.create_video_track("screen", source.clone());
    let transceiver = pc
        .add_transceiver(
            MediaStreamTrack::Video(track),
            RtpTransceiverInit {
                direction: RtpTransceiverDirection::SendOnly,
                stream_ids: vec!["remvanta".into()],
                send_encodings: Vec::new(),
            },
        )
        .map_err(|e| anyhow!("add transceiver: {e:?}"))?;

    let backends: Vec<_> = VideoEncoderBackend::list_available().into_iter().collect();
    eprintln!("encoder backends available: {backends:?}");
    if cfg.hardware {
        if !backends.contains(&VideoEncoderBackend::VideoToolbox) {
            bail!("VideoToolbox is not available in this libwebrtc build");
        }
        transceiver
            .sender()
            .set_video_encoder_backend(VideoEncoderBackend::VideoToolbox);
    }

    // Offer only the requested codec (plus its retransmission format), so the test
    // proves that codec and cannot silently fall back to another.
    let wanted = format!("video/{}", cfg.codec);
    let codecs: Vec<_> = factory
        .get_rtp_sender_capabilities(MediaType::Video)
        .codecs
        .into_iter()
        .filter(|c| {
            let mime = c.mime_type.to_lowercase();
            mime == wanted || mime == "video/rtx"
        })
        .collect();
    if !codecs.iter().any(|c| c.mime_type.to_lowercase() == wanted) {
        bail!("this libwebrtc build cannot send {}", cfg.codec);
    }
    transceiver
        .set_codec_preferences(codecs)
        .map_err(|e| anyhow!("codec preferences: {e:?}"))?;

    // A data channel as well, because the product's control path depends on SCTP.
    let channel = pc
        .create_data_channel("control", DataChannelInit::default())
        .map_err(|e| anyhow!("data channel: {e:?}"))?;
    let echo = channel.clone();
    channel.on_message(Some(Box::new(move |message| {
        let _ = echo.send(message.data, message.binary);
    })));

    let offer = pc
        .create_offer(OfferOptions::default())
        .await
        .map_err(|e| anyhow!("offer: {e:?}"))?;
    let offer_sdp = offer.to_string();
    pc.set_local_description(offer)
        .await
        .map_err(|e| anyhow!("local description: {e:?}"))?;
    tx.send(Message::text(
        json!({"type": "offer", "sdp": offer_sdp}).to_string(),
    ))
    .await?;

    let stop = Arc::new(AtomicBool::new(false));
    let frames = Arc::new(AtomicU64::new(0));
    spawn_capture(source, stop.clone(), frames.clone());

    let result: Result<()> = async {
        loop {
            tokio::select! {
                outgoing = out_rx.recv() => match outgoing {
                    Some(Outgoing::Ice(value)) => tx.send(Message::text(value.to_string())).await?,
                    Some(Outgoing::State(state)) => {
                        eprintln!("peer: {state}");
                        tx.send(Message::text(json!({"type": "state", "state": state}).to_string())).await?;
                    }
                    None => break,
                },
                incoming = rx.next() => {
                    let Some(message) = incoming else { break };
                    let Message::Text(text) = message? else { continue };
                    let value: Value = serde_json::from_str(text.as_str())?;
                    match value["type"].as_str() {
                        Some("answer") => {
                            let sdp = value["sdp"].as_str().context("answer without sdp")?;
                            let answer = SessionDescription::parse(sdp, SdpType::Answer)
                                .map_err(|e| anyhow!("answer: {e}"))?;
                            pc.set_remote_description(answer).await
                                .map_err(|e| anyhow!("remote description: {e:?}"))?;
                        }
                        Some("ice") => {
                            let candidate = IceCandidate::parse(
                                value["sdpMid"].as_str().unwrap_or("0"),
                                value["sdpMLineIndex"].as_i64().unwrap_or(0) as i32,
                                value["candidate"].as_str().unwrap_or_default(),
                            ).map_err(|e| anyhow!("candidate: {e}"))?;
                            pc.add_ice_candidate(candidate).await
                                .map_err(|e| anyhow!("add candidate: {e:?}"))?;
                        }
                        Some("stats") => println!(
                            "RESULT {} captured={}",
                            value["summary"],
                            frames.load(Ordering::Relaxed)
                        ),
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }
    .await;

    stop.store(true, Ordering::Relaxed);
    pc.close();
    result
}

async fn serve_page(mut stream: TcpStream) -> Result<()> {
    let mut buffer = [0u8; 2048];
    let _ = tokio::time::timeout(Duration::from_secs(2), stream.readable()).await;
    let _ = stream.try_read(&mut buffer);
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{}",
        PAGE.len(),
        PAGE
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let cfg = parse_args()?;
    if cfg.list_sources {
        list_sources();
        return Ok(());
    }
    // Loopback only: this program has no authentication.
    let listener = TcpListener::bind(("127.0.0.1", cfg.port)).await?;
    eprintln!(
        "proof: http://127.0.0.1:{} codec={} relay_only={}",
        cfg.port, cfg.codec, cfg.relay_only
    );
    loop {
        let (stream, _) = listener.accept().await?;
        let cfg = cfg.clone();
        tokio::spawn(async move {
            let mut head = [0u8; 1024];
            let read =
                match tokio::time::timeout(Duration::from_secs(5), stream.peek(&mut head)).await {
                    Ok(Ok(read)) => read,
                    _ => return,
                };
            let is_websocket = String::from_utf8_lossy(&head[..read])
                .to_lowercase()
                .contains("upgrade: websocket");
            let outcome = if is_websocket {
                match tokio_tungstenite::accept_async(stream).await {
                    Ok(ws) => run_session(ws, cfg).await,
                    Err(error) => Err(error.into()),
                }
            } else {
                serve_page(stream).await
            };
            if let Err(error) = outcome {
                eprintln!("session ended: {error:#}");
            }
        });
    }
}
