//! Screen capture on the host, through libwebrtc's own desktop capturer.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use libwebrtc::{
    desktop_capturer::{CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions},
    native::yuv_helper,
    prelude::*,
    video_source::native::NativeVideoSource,
};

/// The widest picture that is sent. Wider screens are scaled down.
const MAX_WIDTH: u32 = 1920;
const FRAMES_PER_SECOND: u64 = 30;

/// Sends a drawn picture instead of the screen: a plain desktop with two windows and a
/// block that moves, so that a viewer can tell the stream is live. For tests and for
/// screenshots that must not show a real person's screen.
pub fn start_pattern(source: NativeVideoSource, stop: Arc<AtomicBool>, on_start: impl Fn(bool) + Send + Sync + 'static) {
    const WIDTH: usize = 1280;
    const HEIGHT: usize = 800;
    std::thread::Builder::new()
        .name("remvanta-pattern".into())
        .spawn(move || {
            let started = Instant::now();
            let mut bgra = vec![0u8; WIDTH * HEIGHT * 4];
            let mut tick = 0usize;
            let interval = Duration::from_micros(1_000_000 / FRAMES_PER_SECOND);
            while !stop.load(Ordering::Relaxed) {
                let began = Instant::now();
                let mut fill = |x0: usize, y0: usize, w: usize, h: usize, rgb: [u8; 3]| {
                    for y in y0..(y0 + h).min(HEIGHT) {
                        for x in x0..(x0 + w).min(WIDTH) {
                            let at = (y * WIDTH + x) * 4;
                            bgra[at..at + 4].copy_from_slice(&[rgb[2], rgb[1], rgb[0], 255]);
                        }
                    }
                };
                fill(0, 0, WIDTH, HEIGHT, [0x3b, 0x6e, 0xa5]); // desktop
                fill(0, 0, WIDTH, 28, [0xe9, 0xec, 0xf0]); // menu bar
                fill(90, 90, 620, 420, [0xff, 0xff, 0xff]); // a window
                fill(90, 90, 620, 34, [0xd9, 0xdd, 0xe3]);
                for line in 0..9 {
                    fill(120, 150 + line * 34, 300 + (line * 97) % 250, 12, [0x9c, 0xa3, 0xaf]);
                }
                fill(560, 300, 600, 380, [0x1b, 0x1f, 0x26]); // a dark window in front
                fill(560, 300, 600, 34, [0x2a, 0x31, 0x3c]);
                for line in 0..7 {
                    fill(590, 360 + line * 34, 220 + (line * 131) % 300, 12, [0x6b, 0x72, 0x80]);
                }
                fill(380, HEIGHT - 70, 520, 56, [0xe9, 0xec, 0xf0]); // dock
                for icon in 0..8 {
                    fill(396 + icon * 62, HEIGHT - 62, 40, 40, [0x17 + icon as u8 * 24, 0x60, 0xa0 - icon as u8 * 12]);
                }
                // The part that moves, so a frozen stream is noticed.
                fill(120 + (tick * 4) % 520, 470, 46, 14, [0x25, 0x63, 0xeb]);
                tick += 1;

                let mut i420 = I420Buffer::new(WIDTH as u32, HEIGHT as u32);
                let (stride_y, stride_u, stride_v) = i420.strides();
                let (y, u, v) = i420.data_mut();
                yuv_helper::argb_to_i420(&bgra, (WIDTH * 4) as u32, y, stride_y, u, stride_u, v, stride_v, WIDTH as i32, HEIGHT as i32);
                let mut video = VideoFrame::new(VideoRotation::VideoRotation0, i420);
                video.timestamp_us = started.elapsed().as_micros() as i64;
                source.capture_frame(&video);
                if tick == 1 {
                    on_start(true);
                }
                if let Some(rest) = interval.checked_sub(began.elapsed()) {
                    std::thread::sleep(rest);
                }
            }
        })
        .expect("the pattern thread");
}

/// Who gets the pictures right now.
struct Target {
    source: NativeVideoSource,
    stop: Arc<AtomicBool>,
    on_start: Box<dyn Fn(bool) + Send + Sync>,
    since: Instant,
    reported: bool,
    /// The newest picture, kept so that a screen that does not change is still sent.
    latest: Option<(I420Buffer, Instant)>,
}

static TARGET: Mutex<Option<Target>> = Mutex::new(None);
static WORKER: std::sync::Once = std::sync::Once::new();

/// Captures the main screen into `source` until `stop` is set.
///
/// The process has one capturer, made at the first session and kept until the process
/// ends. Between sessions it is idle: no picture is asked for. It is kept because letting
/// go of libwebrtc's capturer on macOS left screen capture unusable for other programs
/// built on libwebrtc until this process quit (seen 2026-12-19, see docs/core-interface.md).
pub fn start(source: NativeVideoSource, stop: Arc<AtomicBool>, on_start: impl Fn(bool) + Send + Sync + 'static) {
    if let Ok(mut target) = TARGET.lock() {
        *target = Some(Target { source, stop, on_start: Box::new(on_start), since: Instant::now(), reported: false, latest: None });
    }
    WORKER.call_once(|| {
        std::thread::Builder::new().name("remvanta-capture".into()).spawn(worker).expect("the capture thread");
    });
}

fn report(target: &mut Target, ok: bool) {
    if !target.reported {
        target.reported = true;
        (target.on_start)(ok);
    }
}

fn worker() {
    let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
    options.set_include_cursor(true);
    // Capture the main screen without the system's picker window.
    #[cfg(target_os = "macos")]
    options.set_sck_system_picker(false);
    let Some(mut capturer) = DesktopCapturer::new(options) else {
        // No capturer on this system: every session is told so.
        loop {
            if let Ok(mut target) = TARGET.lock()
                && let Some(target) = target.as_mut()
            {
                report(target, false);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    let sources = capturer.get_source_list();
    let epoch = Instant::now();
    capturer.start_capture(sources.into_iter().next(), move |result| {
        let Ok(mut slot) = TARGET.lock() else { return };
        let Some(target) = slot.as_mut() else { return };
        if target.stop.load(Ordering::Relaxed) {
            return;
        }
        let frame = match result {
            Ok(frame) => frame,
            // "Nothing new yet": normal while the screen does not change.
            Err(CaptureError::Temporary) => return,
            Err(CaptureError::Permanent) => return report(target, false),
        };
        let (width, height) = (frame.width(), frame.height());
        if width < 2 || height < 2 {
            return;
        }
        let mut i420 = I420Buffer::new(width as u32, height as u32);
        let (stride_y, stride_u, stride_v) = i420.strides();
        let (y, u, v) = i420.data_mut();
        // libwebrtc desktop frames are BGRA in memory, which libyuv calls ARGB.
        yuv_helper::argb_to_i420(frame.data(), frame.stride(), y, stride_y, u, stride_u, v, stride_v, width, height);
        let mut buffer = if width as u32 > MAX_WIDTH {
            let scaled = (height as u32 * MAX_WIDTH / width as u32) & !1;
            i420.scale(MAX_WIDTH as i32, scaled as i32)
        } else {
            i420
        };
        // A second copy of the same size, for sending again later.
        let copy = buffer.scale(buffer.width() as i32, buffer.height() as i32);
        let mut video = VideoFrame::new(VideoRotation::VideoRotation0, buffer);
        video.timestamp_us = epoch.elapsed().as_micros() as i64;
        target.source.capture_frame(&video);
        target.latest = Some((copy, Instant::now()));
        report(target, true);
    });
    let interval = Duration::from_micros(1_000_000 / FRAMES_PER_SECOND);
    loop {
        let tick = Instant::now();
        let active = {
            let Ok(mut slot) = TARGET.lock() else { return };
            if slot.as_ref().is_some_and(|t| t.stop.load(Ordering::Relaxed)) {
                *slot = None;
            }
            if let Some(target) = slot.as_mut() {
                // A still screen: say the same picture again a few times a second, so a
                // viewer that just connected, or lost a packet, has something to show.
                if let Some((buffer, sent)) = target.latest.as_mut()
                    && sent.elapsed() > Duration::from_millis(250)
                {
                    let again = buffer.scale(buffer.width() as i32, buffer.height() as i32);
                    let mut video = VideoFrame::new(VideoRotation::VideoRotation0, again);
                    video.timestamp_us = epoch.elapsed().as_micros() as i64;
                    target.source.capture_frame(&video);
                    *sent = Instant::now();
                }
                // Nothing at all after five seconds means the system is not letting us look.
                if target.since.elapsed() > Duration::from_secs(5) {
                    report(target, false);
                }
                true
            } else {
                false
            }
        };
        if !active {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        // Outside the lock: the callback above runs inside this call and takes it.
        capturer.capture_frame();
        if let Some(rest) = interval.checked_sub(tick.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

/// What screen capture gives on this computer during `seconds`: for diagnosis.
pub struct CaptureCheck {
    pub sources: usize,
    pub first_frame_after: Option<Duration>,
    pub frames: u32,
    pub temporary_errors: u32,
    pub permanent_errors: u32,
    pub width: i32,
    pub height: i32,
}

pub fn check(seconds: u64) -> Option<CaptureCheck> {
    let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
    options.set_include_cursor(true);
    #[cfg(target_os = "macos")]
    options.set_sck_system_picker(false);
    let mut capturer = DesktopCapturer::new(options)?;
    let sources = capturer.get_source_list();
    let result = Arc::new(Mutex::new(CaptureCheck {
        sources: sources.len(),
        first_frame_after: None,
        frames: 0,
        temporary_errors: 0,
        permanent_errors: 0,
        width: 0,
        height: 0,
    }));
    let started = Instant::now();
    let seen = result.clone();
    capturer.start_capture(sources.into_iter().next(), move |frame| {
        let Ok(mut seen) = seen.lock() else { return };
        match frame {
            Ok(frame) => {
                seen.first_frame_after.get_or_insert(started.elapsed());
                seen.frames += 1;
                (seen.width, seen.height) = (frame.width(), frame.height());
            }
            Err(CaptureError::Temporary) => seen.temporary_errors += 1,
            Err(CaptureError::Permanent) => seen.permanent_errors += 1,
        }
    });
    while started.elapsed() < Duration::from_secs(seconds) {
        capturer.capture_frame();
        std::thread::sleep(Duration::from_millis(33));
    }
    // Kept, not dropped, for the reason given at `start`.
    std::mem::forget(capturer);
    let seen = result.lock().ok()?;
    Some(CaptureCheck {
        sources: seen.sources,
        first_frame_after: seen.first_frame_after,
        frames: seen.frames,
        temporary_errors: seen.temporary_errors,
        permanent_errors: seen.permanent_errors,
        width: seen.width,
        height: seen.height,
    })
}
