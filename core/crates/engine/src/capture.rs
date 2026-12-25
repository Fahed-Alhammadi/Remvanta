//! Screen capture on the host, through libwebrtc's own desktop capturer.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use libwebrtc::{
    desktop_capturer::{CaptureError, CaptureSource, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions},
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

/// A screen of this computer that can be shared. The id is the system's own number for it,
/// as text; the name is what the system calls it, and may be empty.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Display {
    pub id: String,
    pub name: String,
}

/// The part of the desktop the pictures come from, in the system's own pixels. Input is
/// applied inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shared {
    /// The screen's number, or none when the system gave no list and shares its main screen.
    pub source: Option<u64>,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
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
    /// How often the system answered "nothing new yet" before the first picture.
    waits: u32,
}

static TARGET: Mutex<Option<Target>> = Mutex::new(None);
static WORKER: std::sync::Once = std::sync::Once::new();
/// The screens the system listed, in its order. Filled when capture first starts.
static SOURCES: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());
/// The screen that was asked for. None means the first one.
static WANTED: Mutex<Option<u64>> = Mutex::new(None);
/// The screen whose pictures are passed on right now.
static ACTIVE: Mutex<Option<u64>> = Mutex::new(None);
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
/// How many of the system's capturers this process holds right now.
static HELD: AtomicUsize = AtomicUsize::new(0);

/// Captures a screen into `source` until `stop` is set. It starts with the first screen the
/// system lists; `choose` changes it.
///
/// The process makes one capturer for each screen it is asked to share. On macOS they are let
/// go of when the session ends: there the system goes on delivering pictures to a capturer
/// that nobody asks for any. Elsewhere they are kept, and give a picture only when asked. See
/// docs/core-interface.md.
pub fn start(source: NativeVideoSource, stop: Arc<AtomicBool>, on_start: impl Fn(bool) + Send + Sync + 'static) {
    if let Ok(mut wanted) = WANTED.lock() {
        *wanted = None;
    }
    if let Ok(mut target) = TARGET.lock() {
        *target =
            Some(Target { source, stop, on_start: Box::new(on_start), since: Instant::now(), reported: false, latest: None, waits: 0 });
    }
    WORKER.call_once(|| {
        std::thread::Builder::new().name("remvanta-capture".into()).spawn(worker).expect("the capture thread");
    });
}

/// The screens that can be shared, and the id of the one that is. Empty until capture has
/// started once, and on a system that gives no list.
pub fn displays() -> (Vec<Display>, String) {
    let sources = SOURCES.lock().map(|s| s.clone()).unwrap_or_default();
    let wanted = WANTED.lock().ok().and_then(|w| *w).or(sources.first().map(|s| s.0));
    let displays = sources.into_iter().map(|(id, name)| Display { id: id.to_string(), name }).collect();
    (displays, wanted.map(|id| id.to_string()).unwrap_or_default())
}

/// Shares another screen from now on. False when there is no screen with this id.
pub fn choose(id: &str) -> bool {
    let Ok(id) = id.parse::<u64>() else { return false };
    if !SOURCES.lock().is_ok_and(|sources| sources.iter().any(|(known, _)| *known == id)) {
        return false;
    }
    WANTED.lock().map(|mut wanted| *wanted = Some(id)).is_ok()
}

/// Where the pictures came from last. None before the first picture.
pub fn shared() -> Option<Shared> {
    SHARED.lock().ok().and_then(|s| *s)
}

/// Says once whether capture works, and writes why in the log when it does not.
fn report(target: &mut Target, outcome: Result<(i32, i32), &str>) {
    if !target.reported {
        target.reported = true;
        match outcome {
            Ok((width, height)) => {
                log!("screen capture: first picture after {} ms, {width} x {height}", target.since.elapsed().as_millis())
            }
            Err(why) => log!("screen capture failed: {why} ({} \"nothing new\" answers before that)", target.waits),
        }
        (target.on_start)(outcome.is_ok());
    }
}

fn options() -> DesktopCapturerOptions {
    let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
    options.set_include_cursor(true);
    // Capture a screen without the system's picker window.
    #[cfg(target_os = "macos")]
    options.set_sck_system_picker(false);
    options
}

/// Starts `capturer` on one screen. Its pictures are passed on only while that screen is
/// the chosen one.
fn begin(mut capturer: DesktopCapturer, source: Option<CaptureSource>, epoch: Instant) -> DesktopCapturer {
    let key = source.as_ref().map(CaptureSource::id);
    capturer.start_capture(source, move |result| {
        let Ok(mut slot) = TARGET.lock() else { return };
        let Some(target) = slot.as_mut() else { return };
        if target.stop.load(Ordering::Relaxed) || ACTIVE.lock().map_or(true, |active| *active != key) {
            return;
        }
        let frame = match result {
            Ok(frame) => frame,
            // "Nothing new yet": normal while the screen does not change.
            Err(CaptureError::Temporary) => {
                target.waits += 1;
                return;
            }
            Err(CaptureError::Permanent) => return report(target, Err("the system's capturer reported a permanent error")),
        };
        let (width, height) = (frame.width(), frame.height());
        if width < 2 || height < 2 {
            return;
        }
        if let Ok(mut shared) = SHARED.lock() {
            *shared = Some(Shared { source: key, left: frame.left(), top: frame.top(), width, height });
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
        report(target, Ok((width, height)));
    });
    capturer
}

fn worker() {
    let Some(first) = DesktopCapturer::new(options()) else {
        // No capturer on this system: every session is told so.
        loop {
            if let Ok(mut target) = TARGET.lock()
                && let Some(target) = target.as_mut()
            {
                report(target, Err("the system gave no screen capturer"));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    let sources = first.get_source_list();
    log!("screen capture: the system lists {} screen(s)", sources.len());
    if let Ok(mut known) = SOURCES.lock() {
        *known = sources.iter().map(|s| (s.id(), s.title())).collect();
    }
    let epoch = Instant::now();
    let default = sources.first().map(CaptureSource::id);
    let mut active = default;
    if let Ok(mut now) = ACTIVE.lock() {
        *now = active;
    }
    // One capturer for each screen that was shared.
    let mut capturers = vec![(active, begin(first, sources.first().cloned(), epoch))];
    HELD.store(capturers.len(), Ordering::Relaxed);
    let interval = Duration::from_micros(1_000_000 / FRAMES_PER_SECOND);
    loop {
        let tick = Instant::now();
        let running = {
            let Ok(mut slot) = TARGET.lock() else { return };
            if slot.as_ref().is_some_and(|t| t.stop.load(Ordering::Relaxed)) {
                *slot = None;
            }
            slot.is_some()
        };
        if !running {
            if cfg!(target_os = "macos") && !capturers.is_empty() {
                capturers.clear();
                HELD.store(0, Ordering::Relaxed);
                log!("screen capture: stopped");
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        let wanted = WANTED.lock().ok().and_then(|w| *w).or(default);
        if wanted != active || capturers.is_empty() {
            if !capturers.iter().any(|(key, _)| *key == wanted) {
                let source = sources.iter().find(|s| Some(s.id()) == wanted).cloned();
                match DesktopCapturer::new(options()) {
                    // Without a list there is no source to name: the system shares its main screen.
                    Some(capturer) if source.is_some() || wanted.is_none() => {
                        capturers.push((wanted, begin(capturer, source, epoch)));
                        HELD.store(capturers.len(), Ordering::Relaxed);
                    }
                    _ if capturers.is_empty() => {
                        if let Ok(mut slot) = TARGET.lock()
                            && let Some(target) = slot.as_mut()
                        {
                            report(target, Err("the system gave no screen capturer"));
                        }
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    }
                    // This screen cannot be shared: stay on the one that works.
                    _ => {
                        if let Ok(mut wanted) = WANTED.lock() {
                            *wanted = active;
                        }
                        continue;
                    }
                }
            }
            active = wanted;
            if let Ok(mut now) = ACTIVE.lock() {
                *now = active;
            }
            // The other screen's last picture must not be sent again.
            if let Ok(mut slot) = TARGET.lock()
                && let Some(target) = slot.as_mut()
            {
                target.latest = None;
            }
        }
        if let Ok(mut slot) = TARGET.lock()
            && let Some(target) = slot.as_mut()
        {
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
                report(target, Err("no picture came within 5 seconds"));
            }
        }
        // Outside the lock: the callback runs inside this call and takes it.
        if let Some((_, capturer)) = capturers.iter_mut().find(|(key, _)| *key == active) {
            capturer.capture_frame();
        }
        if let Some(rest) = interval.checked_sub(tick.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

/// What screen capture gives on this computer during `seconds`: for diagnosis.
pub struct CaptureCheck {
    pub displays: Vec<Display>,
    pub first_frame_after: Option<Duration>,
    pub frames: u32,
    pub temporary_errors: u32,
    pub permanent_errors: u32,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// Looks at the screen in place `pick` of the system's list (the first one without it).
pub fn check(seconds: u64, pick: Option<usize>) -> Option<CaptureCheck> {
    let mut capturer = DesktopCapturer::new(options())?;
    let sources = capturer.get_source_list();
    let result = Arc::new(Mutex::new(CaptureCheck {
        displays: sources.iter().map(|s| Display { id: s.id().to_string(), name: s.title() }).collect(),
        first_frame_after: None,
        frames: 0,
        temporary_errors: 0,
        permanent_errors: 0,
        left: 0,
        top: 0,
        width: 0,
        height: 0,
    }));
    let started = Instant::now();
    let seen = result.clone();
    capturer.start_capture(sources.into_iter().nth(pick.unwrap_or(0)), move |frame| {
        let Ok(mut seen) = seen.lock() else { return };
        match frame {
            Ok(frame) => {
                seen.first_frame_after.get_or_insert(started.elapsed());
                seen.frames += 1;
                (seen.left, seen.top, seen.width, seen.height) = (frame.left(), frame.top(), frame.width(), frame.height());
            }
            Err(CaptureError::Temporary) => seen.temporary_errors += 1,
            Err(CaptureError::Permanent) => seen.permanent_errors += 1,
        }
    });
    while started.elapsed() < Duration::from_secs(seconds) {
        capturer.capture_frame();
        std::thread::sleep(Duration::from_millis(33));
    }
    // Only macOS needs it gone (see `start`); elsewhere it stays until the program ends.
    if cfg!(not(target_os = "macos")) {
        std::mem::forget(capturer);
    }
    let mut seen = result.lock().ok()?;
    Some(CaptureCheck {
        displays: std::mem::take(&mut seen.displays),
        first_frame_after: seen.first_frame_after,
        frames: seen.frames,
        temporary_errors: seen.temporary_errors,
        permanent_errors: seen.permanent_errors,
        left: seen.left,
        top: seen.top,
        width: seen.width,
        height: seen.height,
    })
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn wait(what: &str, limit: Duration, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < limit, "{what} did not happen within {limit:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Needs a Mac whose terminal may record the screen, so it runs by hand:
    /// `cargo test -p remvanta-engine --lib capture -- --ignored`. It keeps no picture. It sees
    /// that the capturer is gone, not that macOS stopped: that was measured by hand.
    #[test]
    #[ignore = "needs permission to record the screen"]
    fn the_screen_is_let_go_of_after_every_session() {
        // The picture source starts a task of its own.
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _inside = runtime.enter();
        for session in 1..=3 {
            let stop = Arc::new(AtomicBool::new(false));
            let started = Arc::new(Mutex::new(None));
            let told = started.clone();
            let source = NativeVideoSource::new(VideoResolution { width: 1280, height: 720 }, true);
            start(source, stop.clone(), move |ok| *told.lock().unwrap() = Some(ok));
            wait("the first picture", Duration::from_secs(6), || started.lock().unwrap().is_some());
            assert_eq!(*started.lock().unwrap(), Some(true), "session {session} got no picture");
            assert_eq!(HELD.load(Ordering::Relaxed), 1);
            stop.store(true, Ordering::Relaxed);
            wait("letting go of the screen", Duration::from_secs(1), || HELD.load(Ordering::Relaxed) == 0);
        }
    }
}
