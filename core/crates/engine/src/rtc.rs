//! The WebRTC side of one session, on top of libwebrtc.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use anyhow::{Result, anyhow};
use futures_util::StreamExt;
use libwebrtc::{
    MediaType,
    audio_source::{AudioSourceOptions, native::NativeAudioSource},
    audio_stream::native::NativeAudioStream,
    peer_connection_factory::native::PeerConnectionFactoryExt,
    prelude::*,
    stats::RtcStats,
    video_source::native::NativeVideoSource,
    video_stream::native::NativeVideoStream,
};
use remvanta_protocol::wire;
use uuid::Uuid;

use crate::runtime::{Frame, FrameSink};

/// What a peer connection tells the session loop.
pub enum RtcEvent {
    Ice(wire::RtcIce),
    State(PeerConnectionState),
    /// A message on one of the input channels.
    Message(Vec<u8>),
    /// A message on the clipboard channel.
    Clipboard(Vec<u8>),
    /// A message on the files channel, and whether it is binary.
    Files(Vec<u8>, bool),
    /// The controller decoded its first frame.
    FirstFrame(u32, u32),
    /// The picture changed size, for example because another screen is shared now.
    Resized(u32, u32),
    /// The host's capture gave its first frame (true) or was refused (false).
    Capture(bool),
    /// The host could (true) or could not (false) start recording its sound.
    AudioCapture(bool),
    /// The controller measured what it hears, about twice a second.
    Heard(crate::audio::Heard),
}

pub type Emit = Arc<dyn Fn(RtcEvent) + Send + Sync>;

pub struct Peer {
    pub pc: PeerConnection,
    pub control: Option<DataChannel>,
    pub pointer: Option<DataChannel>,
    /// Exists only in a session that was granted the clipboard.
    pub clipboard: Option<DataChannel>,
    /// Exists only in a session that was granted files.
    pub files: Option<DataChannel>,
    source: Option<NativeVideoSource>,
    /// Host: exists only in a session that was granted the sound.
    audio_source: Option<NativeAudioSource>,
    /// Controller: the host's sound, once it arrived.
    heard: Arc<std::sync::Mutex<Option<RtcAudioTrack>>>,
    capture_stop: Arc<AtomicBool>,
    /// Set when the sound is no longer wanted, or with the end.
    sound_stop: Arc<AtomicBool>,
    capturing: bool,
    /// Channels opened by the other side arrive here.
    incoming: Arc<std::sync::Mutex<Vec<DataChannel>>>,
}

fn connection(factory: &PeerConnectionFactory, ice_servers: &[wire::IceServer], emit: &Emit) -> Result<PeerConnection> {
    let mut config = RtcConfiguration::default();
    config.ice_servers = ice_servers
        .iter()
        .map(|s| IceServer { urls: s.urls.clone(), username: s.username.clone(), password: s.credential.clone() })
        .collect();
    if std::env::var("REMVANTA_RELAY_ONLY").is_ok_and(|v| v == "1") {
        config.ice_transport_type = IceTransportsType::Relay;
    }
    let pc = factory.create_peer_connection(config).map_err(|e| anyhow!("peer connection: {e:?}"))?;
    let ice = emit.clone();
    pc.on_ice_candidate(Some(Box::new(move |c| {
        ice(RtcEvent::Ice(wire::RtcIce {
            candidate: c.candidate(),
            sdp_mid: Some(c.sdp_mid()),
            sdp_mline_index: Some(c.sdp_mline_index()),
        }));
    })));
    let state = emit.clone();
    pc.on_connection_state_change(Some(Box::new(move |s| state(RtcEvent::State(s)))));
    Ok(pc)
}

fn listen(channel: &DataChannel, emit: &Emit) {
    let emit = emit.clone();
    if channel.label() == "clipboard" {
        channel.on_message(Some(Box::new(move |message| emit(RtcEvent::Clipboard(message.data.to_vec())))));
    } else if channel.label() == "files" {
        channel.on_message(Some(Box::new(move |message| emit(RtcEvent::Files(message.data.to_vec(), message.binary)))));
    } else {
        channel.on_message(Some(Box::new(move |message| emit(RtcEvent::Message(message.data.to_vec())))));
    }
}

impl Peer {
    /// The host's side: one video track for the screen, the two input channels, and the
    /// clipboard channel if the session was granted the clipboard.
    pub fn host(
        factory: &PeerConnectionFactory,
        ice_servers: &[wire::IceServer],
        emit: &Emit,
        clipboard: bool,
        files: bool,
        audio: bool,
    ) -> Result<Self> {
        let pc = connection(factory, ice_servers, emit)?;
        // The computer's sound as it is: nothing that is meant for voices is applied to it.
        let audio_source = audio.then(|| {
            let plain = AudioSourceOptions { echo_cancellation: false, noise_suppression: false, auto_gain_control: false };
            NativeAudioSource::new(plain, crate::audio::RATE, crate::audio::CHANNELS, 0)
        });
        if let Some(source) = &audio_source {
            let track = factory.create_audio_track("sound", source.clone());
            pc.add_transceiver(
                MediaStreamTrack::Audio(track),
                RtpTransceiverInit {
                    direction: RtpTransceiverDirection::SendOnly,
                    stream_ids: vec!["remvanta".into()],
                    send_encodings: Vec::new(),
                },
            )
            .map_err(|e| anyhow!("add transceiver: {e:?}"))?;
        }
        let source = NativeVideoSource::new(VideoResolution { width: 1920, height: 1080 }, true);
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
        // H.264 first, VP8 as the fallback every build has. Nothing else is offered.
        let mut codecs: Vec<_> = factory
            .get_rtp_sender_capabilities(MediaType::Video)
            .codecs
            .into_iter()
            .filter(|c| matches!(c.mime_type.to_lowercase().as_str(), "video/h264" | "video/vp8" | "video/rtx"))
            .collect();
        let rank = |mime: &str| match mime.to_lowercase().as_str() {
            "video/h264" => 0,
            "video/vp8" => 1,
            _ => 2,
        };
        codecs.sort_by_key(|c| rank(&c.mime_type));
        transceiver.set_codec_preferences(codecs).map_err(|e| anyhow!("codec preferences: {e:?}"))?;

        let control = pc.create_data_channel("control", DataChannelInit::default()).map_err(|e| anyhow!("data channel: {e:?}"))?;
        let pointer = pc
            .create_data_channel("pointer", DataChannelInit { ordered: false, max_retransmits: Some(0), ..DataChannelInit::default() })
            .map_err(|e| anyhow!("data channel: {e:?}"))?;
        listen(&control, emit);
        listen(&pointer, emit);
        let clipboard = if clipboard {
            let channel = pc.create_data_channel("clipboard", DataChannelInit::default()).map_err(|e| anyhow!("data channel: {e:?}"))?;
            listen(&channel, emit);
            Some(channel)
        } else {
            None
        };
        let files = if files {
            let channel = pc.create_data_channel("files", DataChannelInit::default()).map_err(|e| anyhow!("data channel: {e:?}"))?;
            listen(&channel, emit);
            Some(channel)
        } else {
            None
        };
        Ok(Peer {
            pc,
            control: Some(control),
            pointer: Some(pointer),
            clipboard,
            files,
            source: Some(source),
            audio_source,
            heard: Arc::default(),
            capture_stop: Arc::default(),
            sound_stop: Arc::default(),
            capturing: false,
            incoming: Arc::default(),
        })
    }

    /// The controller's side: it receives the screen and opens nothing itself.
    pub fn controller(
        factory: &PeerConnectionFactory,
        ice_servers: &[wire::IceServer],
        emit: &Emit,
        session_id: Uuid,
        sink: Option<FrameSink>,
    ) -> Result<Self> {
        let pc = connection(factory, ice_servers, emit)?;
        let incoming: Arc<std::sync::Mutex<Vec<DataChannel>>> = Arc::default();
        let (channels, channel_emit) = (incoming.clone(), emit.clone());
        pc.on_data_channel(Some(Box::new(move |channel| {
            listen(&channel, &channel_emit);
            channels.lock().expect("channels").push(channel);
        })));
        let track_emit = emit.clone();
        // libwebrtc calls back on its own threads, which are not part of the async runtime.
        let runtime = tokio::runtime::Handle::current();
        let heard: Arc<std::sync::Mutex<Option<RtcAudioTrack>>> = Arc::default();
        let keep = heard.clone();
        pc.on_track(Some(Box::new(move |event| {
            let track = match event.track {
                MediaStreamTrack::Video(track) => track,
                MediaStreamTrack::Audio(track) => {
                    // The sound is played by libwebrtc itself when the app asked for that.
                    // Here it is only measured, for the speaker sign and for tests.
                    *keep.lock().expect("sound") = Some(track.clone());
                    let emit = track_emit.clone();
                    runtime.spawn(async move {
                        let mut stream = NativeAudioStream::new(track, crate::audio::RATE as i32, crate::audio::CHANNELS as i32);
                        let mut window: Vec<i16> = Vec::with_capacity(crate::audio::RATE as usize);
                        while let Some(frame) = stream.next().await {
                            window.extend_from_slice(&frame.data);
                            if window.len() >= crate::audio::RATE as usize {
                                emit(RtcEvent::Heard(crate::audio::measure(&window)));
                                window.clear();
                            }
                        }
                    });
                    return;
                }
            };
            let (emit, sink) = (track_emit.clone(), sink.clone());
            runtime.spawn(async move {
                let mut stream = NativeVideoStream::new(track);
                let mut size = None;
                while let Some(frame) = stream.next().await {
                    let buffer = frame.buffer.to_i420();
                    let (width, height) = (buffer.width(), buffer.height());
                    if size != Some((width, height)) {
                        emit(if size.is_none() { RtcEvent::FirstFrame(width, height) } else { RtcEvent::Resized(width, height) });
                        size = Some((width, height));
                    }
                    if let Some(sink) = &sink {
                        let (stride_y, stride_u, stride_v) = buffer.strides();
                        let (y, u, v) = buffer.data();
                        sink(session_id, &Frame { width, height, y, u, v, stride_y, stride_u, stride_v });
                    }
                }
            });
        })));
        Ok(Peer {
            pc,
            control: None,
            pointer: None,
            clipboard: None,
            files: None,
            source: None,
            audio_source: None,
            heard,
            capture_stop: Arc::default(),
            sound_stop: Arc::default(),
            capturing: false,
            incoming,
        })
    }

    /// Picks up the channels the host opened, once they have arrived.
    pub fn adopt_channels(&mut self) {
        for channel in self.incoming.lock().expect("channels").drain(..) {
            match channel.label().as_str() {
                "control" => self.control = Some(channel),
                "pointer" => self.pointer = Some(channel),
                "clipboard" => self.clipboard = Some(channel),
                "files" => self.files = Some(channel),
                _ => channel.close(),
            }
        }
    }

    pub async fn offer(&self) -> Result<String> {
        let offer = self.pc.create_offer(OfferOptions::default()).await.map_err(|e| anyhow!("offer: {e:?}"))?;
        let sdp = offer.to_string();
        self.pc.set_local_description(offer).await.map_err(|e| anyhow!("local description: {e:?}"))?;
        Ok(sdp)
    }

    pub async fn answer(&self, offer_sdp: &str) -> Result<String> {
        let offer = SessionDescription::parse(offer_sdp, SdpType::Offer).map_err(|e| anyhow!("offer: {e}"))?;
        self.pc.set_remote_description(offer).await.map_err(|e| anyhow!("remote description: {e:?}"))?;
        let answer = self.pc.create_answer(AnswerOptions::default()).await.map_err(|e| anyhow!("answer: {e:?}"))?;
        let sdp = answer.to_string();
        self.pc.set_local_description(answer).await.map_err(|e| anyhow!("local description: {e:?}"))?;
        Ok(sdp)
    }

    pub async fn accept_answer(&self, answer_sdp: &str) -> Result<()> {
        let answer = SessionDescription::parse(answer_sdp, SdpType::Answer).map_err(|e| anyhow!("answer: {e}"))?;
        self.pc.set_remote_description(answer).await.map_err(|e| anyhow!("remote description: {e:?}"))
    }

    pub async fn add_candidate(&self, ice: &wire::RtcIce) -> Result<()> {
        let candidate = IceCandidate::parse(ice.sdp_mid.as_deref().unwrap_or("0"), ice.sdp_mline_index.unwrap_or(0), &ice.candidate)
            .map_err(|e| anyhow!("candidate: {e}"))?;
        self.pc.add_ice_candidate(candidate).await.map_err(|e| anyhow!("add candidate: {e:?}"))
    }

    /// Starts sending the screen. Only called after the peer is verified and connected.
    /// Controller: stops or resumes playing the host's sound.
    pub fn set_muted(&self, muted: bool) {
        if let Some(track) = self.heard.lock().expect("sound").as_ref() {
            track.set_enabled(!muted);
        }
    }

    /// Host: stops recording what this computer plays, for the rest of the session.
    pub fn stop_sound(&self) {
        self.sound_stop.store(true, Ordering::Relaxed);
    }

    pub fn start_capture(&mut self, emit: &Emit, pattern: bool, audio: crate::audio::AudioMode) {
        let Some(source) = self.source.clone() else {
            return;
        };
        if self.capturing {
            return;
        }
        self.capturing = true;
        if let Some(sound) = self.audio_source.clone().filter(|_| audio != crate::audio::AudioMode::Off) {
            let emit = emit.clone();
            crate::audio::start(sound, self.sound_stop.clone(), audio, tokio::runtime::Handle::current(), move |ok| {
                emit(RtcEvent::AudioCapture(ok))
            });
        }
        let emit = emit.clone();
        if pattern {
            crate::capture::start_pattern(source, self.capture_stop.clone(), move |ok| emit(RtcEvent::Capture(ok)));
        } else {
            crate::capture::start(source, self.capture_stop.clone(), move |ok| emit(RtcEvent::Capture(ok)));
        }
    }

    /// "direct" when the two computers talk to each other, "relay" when through the relay.
    pub async fn route(&self) -> &'static str {
        let Ok(stats) = self.pc.get_stats().await else {
            return "direct";
        };
        let mut selected = None;
        for stat in &stats {
            if let RtcStats::CandidatePair(pair) = stat
                && pair.candidate_pair.nominated
                && pair.candidate_pair.bytes_sent + pair.candidate_pair.bytes_received > 0
            {
                selected = Some((pair.candidate_pair.local_candidate_id.clone(), pair.candidate_pair.remote_candidate_id.clone()));
            }
        }
        let Some((local, remote)) = selected else {
            return "direct";
        };
        let relayed = stats.iter().any(|stat| match stat {
            RtcStats::LocalCandidate(c) => {
                c.rtc.id == local && c.local_candidate.candidate_type == Some(libwebrtc::stats::IceCandidateType::Relay)
            }
            RtcStats::RemoteCandidate(c) => {
                c.rtc.id == remote && c.remote_candidate.candidate_type == Some(libwebrtc::stats::IceCandidateType::Relay)
            }
            _ => false,
        });
        if relayed { "relay" } else { "direct" }
    }

    pub fn send(&self, droppable: bool, text: &str) -> bool {
        let channel = if droppable { self.pointer.as_ref().or(self.control.as_ref()) } else { self.control.as_ref() };
        channel.is_some_and(|c| c.send(text.as_bytes(), false).is_ok())
    }

    pub fn send_clipboard(&self, text: &str) -> bool {
        self.clipboard.as_ref().is_some_and(|c| c.send(text.as_bytes(), false).is_ok())
    }

    /// The files channel as the file transfer code sees it.
    pub fn files_wire(&self) -> Option<Arc<dyn crate::files::Wire>> {
        struct Channel(DataChannel);
        impl crate::files::Wire for Channel {
            fn send(&self, data: &[u8], binary: bool) -> bool {
                self.0.send(data, binary).is_ok()
            }
            fn buffered(&self) -> u64 {
                self.0.buffered_amount()
            }
        }
        self.files.clone().map(|channel| Arc::new(Channel(channel)) as Arc<dyn crate::files::Wire>)
    }

    pub fn close(&mut self) {
        self.sound_stop.store(true, Ordering::Relaxed);
        self.capture_stop.store(true, Ordering::Relaxed);
        self.pc.close();
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.close();
    }
}
