//! Screen capture on the host, through libwebrtc's own desktop capturer.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use libwebrtc::{
    desktop_capturer::{DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions},
    native::yuv_helper,
    prelude::*,
    video_source::native::NativeVideoSource,
};

/// The widest picture that is sent. Wider screens are scaled down.
const MAX_WIDTH: u32 = 1920;
const FRAMES_PER_SECOND: u64 = 30;

/// Captures the main screen into `source` until `stop` is set. `on_start` is told whether
/// the first frame arrived (true) or the system refused (false).
pub fn start(
    source: NativeVideoSource,
    stop: Arc<AtomicBool>,
    on_start: impl Fn(bool) + Send + Sync + 'static,
) {
    std::thread::Builder::new()
        .name("remvanta-capture".into())
        .spawn(move || {
            let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
            options.set_include_cursor(true);
            // The person already agreed in Remvanta's own request; a second, system picker
            // would also make unattended testing impossible.
            options.set_sck_system_picker(false);
            let Some(mut capturer) = DesktopCapturer::new(options) else {
                on_start(false);
                return;
            };
            let sources = capturer.get_source_list();
            let started = Instant::now();
            let reported = AtomicBool::new(false);
            let failures = std::sync::atomic::AtomicU32::new(0);
            capturer.start_capture(sources.into_iter().next(), move |result| {
                let frame = match result {
                    Ok(frame) => frame,
                    Err(_) => {
                        // A few failures at the start are normal; a second of them is not.
                        if failures.fetch_add(1, Ordering::Relaxed) == 30
                            && !reported.swap(true, Ordering::Relaxed)
                        {
                            on_start(false);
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
                    let scaled = (height as u32 * MAX_WIDTH / width as u32) & !1;
                    i420.scale(MAX_WIDTH as i32, scaled as i32)
                } else {
                    i420
                };
                let mut video = VideoFrame::new(VideoRotation::VideoRotation0, buffer);
                video.timestamp_us = started.elapsed().as_micros() as i64;
                source.capture_frame(&video);
                if !reported.swap(true, Ordering::Relaxed) {
                    on_start(true);
                }
            });
            let interval = Duration::from_micros(1_000_000 / FRAMES_PER_SECOND);
            while !stop.load(Ordering::Relaxed) {
                let tick = Instant::now();
                capturer.capture_frame();
                if let Some(rest) = interval.checked_sub(tick.elapsed()) {
                    std::thread::sleep(rest);
                }
            }
        })
        .expect("the capture thread");
}
