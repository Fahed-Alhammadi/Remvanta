//! The C interface of the engine. See `include/remvanta_core.h` for the rules.

use std::{
    ffi::{CStr, CString, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use libwebrtc::native::yuv_helper;
use remvanta_engine::{ClipboardMode, Config, Engine, FrameSink, Hardware, InputMode, KeyStore, permissions};

pub const ABI_VERSION: u32 = 1;

type EventFn = extern "C" fn(context: *mut c_void, json: *const c_char);
type FrameFn = extern "C" fn(context: *mut c_void, session_id: *const u8, width: u32, height: u32, bgra: *const u8, stride: u32);

/// The app's context pointer. The app promises it stays valid until `remvanta_engine_stop`
/// returns and may be used from any thread.
#[derive(Clone, Copy)]
struct Context(*mut c_void);
// SAFETY: the pointer is never dereferenced here, only handed back to the app's callbacks,
// which the header says arrive on the engine's threads.
unsafe impl Send for Context {}
unsafe impl Sync for Context {}

type KeyFn = extern "C" fn(
    context: *mut c_void,
    operation: i32,
    handle: *const u8,
    handle_length: usize,
    message: *const u8,
    message_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i32;

const KEY_CREATE: i32 = 1;
const KEY_PUBLIC: i32 = 2;
const KEY_SIGN: i32 = 3;
const KEY_DELETE: i32 = 4;

/// The app's secure hardware, reached through its one callback.
struct AppKeys {
    function: KeyFn,
    context: Context,
}

impl AppKeys {
    fn call(&self, operation: i32, handle: &[u8], message: &[u8]) -> Option<Vec<u8>> {
        let mut out = vec![0u8; 4096];
        let wrote = (self.function)(
            self.context.0,
            operation,
            handle.as_ptr(),
            handle.len(),
            message.as_ptr(),
            message.len(),
            out.as_mut_ptr(),
            out.len(),
        );
        let wrote = usize::try_from(wrote).ok().filter(|n| *n <= out.len())?;
        out.truncate(wrote);
        Some(out)
    }
}

impl KeyStore for AppKeys {
    fn create(&self) -> Option<Vec<u8>> {
        self.call(KEY_CREATE, &[], &[]).filter(|handle| !handle.is_empty())
    }

    fn public_key(&self, handle: &[u8]) -> Option<Vec<u8>> {
        self.call(KEY_PUBLIC, handle, &[]).filter(|key| key.len() == 65)
    }

    fn sign(&self, handle: &[u8], message: &[u8]) -> Option<Vec<u8>> {
        self.call(KEY_SIGN, handle, message).filter(|signature| signature.len() == 64)
    }

    fn delete(&self, handle: &[u8]) {
        let _ = self.call(KEY_DELETE, handle, &[]);
    }
}

static KEYS: Mutex<Option<Arc<AppKeys>>> = Mutex::new(None);

/// # Safety
/// `function` and `context` stay valid, and usable from any thread, for as long as the
/// process runs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn remvanta_set_key_store(function: Option<KeyFn>, context: *mut c_void) {
    guarded((), || {
        if let Ok(mut keys) = KEYS.lock() {
            *keys = function.map(|function| Arc::new(AppKeys { function, context: Context(context) }));
        }
    })
}

pub struct RemvantaEngine {
    engine: Engine,
}

/// Runs `f`, turning a panic into `fallback`: nothing may unwind into C.
fn guarded<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

/// # Safety
/// `text` is null or points to a zero-terminated string.
unsafe fn text<'a>(text: *const c_char) -> Option<&'a str> {
    if text.is_null() {
        return None;
    }
    // SAFETY: checked for null; the caller promises the terminator.
    unsafe { CStr::from_ptr(text) }.to_str().ok()
}

#[unsafe(no_mangle)]
pub extern "C" fn remvanta_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn remvanta_core_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

/// # Safety
/// `config_json` is a zero-terminated string. `context` stays valid, and usable from any
/// thread, until `remvanta_engine_stop` returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn remvanta_engine_start(
    config_json: *const c_char,
    context: *mut c_void,
    on_event: Option<EventFn>,
    on_frame: Option<FrameFn>,
) -> *mut RemvantaEngine {
    // SAFETY: the caller's promise about `config_json`.
    let config = unsafe { text(config_json) }.map(str::to_owned);
    let context = Context(context);
    guarded(std::ptr::null_mut(), move || {
        let (Some(config), Some(on_event)) = (config, on_event) else { return std::ptr::null_mut() };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&config) else { return std::ptr::null_mut() };
        let word = |key: &str| json[key].as_str().unwrap_or_default().to_owned();
        if word("state_dir").is_empty() {
            return std::ptr::null_mut();
        }
        let config = Config {
            state_dir: PathBuf::from(word("state_dir")),
            platform: word("platform"),
            os_version: word("os_version"),
            app_version: word("app_version"),
            computer_name: word("computer_name"),
            can_host: json["can_host"].as_bool().unwrap_or(false),
            input: if json["system_input"].as_bool().unwrap_or(false) { InputMode::System } else { InputMode::Off },
            // Received files go to the folder the app names. Without one, no files pass.
            files_dir: json["files_dir"].as_str().filter(|d| !d.is_empty()).map(Into::into),
            // An app passes the computer's own clipboard unless it says not to.
            clipboard: if json["clipboard"].as_bool().unwrap_or(true) { ClipboardMode::System } else { ClipboardMode::Off },
            test_pattern: false,
            // An app offers the computer's sound and plays the other computer's sound
            // unless it says not to. Sound moves only in a session that was granted it.
            audio: if json["audio"].as_bool().unwrap_or(true) {
                remvanta_engine::AudioMode::System
            } else {
                remvanta_engine::AudioMode::Off
            },
            audio_playout: json["audio"].as_bool().unwrap_or(true),
            audio_stats: false,
            fail_capture: false,
            // Only a released Windows or Linux app says "updates": true. `update_feed` is
            // for tests; whatever it serves is still checked against the key in the core.
            hardware: KEYS.lock().ok().and_then(|keys| keys.clone()).map(|keys| Hardware(keys as Arc<dyn KeyStore>)),
            update: json["updates"].as_bool().unwrap_or(false).then(|| {
                let mut update = remvanta_engine::UpdateConfig::released();
                if let Some(feed) = json["update_feed"].as_str() {
                    update.feed = feed.to_owned();
                }
                // Another key is taken only by a debug build of the core, for tests. A
                // released core has one key and nothing outside it can change that.
                if cfg!(debug_assertions)
                    && let Some(key) = json["update_key"].as_str()
                {
                    update.public_key = key.to_owned();
                }
                update
            }),
        };
        let events = move |event| {
            let context = context;
            if let Ok(json) = serde_json::to_string(&event).map_err(drop).and_then(|s| CString::new(s).map_err(drop)) {
                on_event(context.0, json.as_ptr());
            }
        };
        let frames = on_frame.map(|on_frame| {
            // One buffer, reused: a session's frames arrive one at a time.
            let buffer: Mutex<Vec<u8>> = Mutex::new(Vec::new());
            Arc::new(move |session: uuid::Uuid, frame: &remvanta_engine::Frame| {
                let context = context;
                let Ok(mut bgra) = buffer.lock() else { return };
                let stride = frame.width * 4;
                bgra.resize((stride * frame.height) as usize, 0);
                // libyuv's "ARGB" is B, G, R, A in memory.
                yuv_helper::i420_to_argb(
                    frame.y,
                    frame.stride_y,
                    frame.u,
                    frame.stride_u,
                    frame.v,
                    frame.stride_v,
                    &mut bgra,
                    stride,
                    frame.width as i32,
                    frame.height as i32,
                );
                on_frame(context.0, session.as_bytes().as_ptr(), frame.width, frame.height, bgra.as_ptr(), stride);
            }) as FrameSink
        });
        match Engine::start(config, events, frames) {
            Ok(engine) => Box::into_raw(Box::new(RemvantaEngine { engine })),
            Err(_) => std::ptr::null_mut(),
        }
    })
}

/// # Safety
/// `engine` came from `remvanta_engine_start` and was not stopped. `command_json` is a
/// zero-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn remvanta_engine_send(engine: *mut RemvantaEngine, command_json: *const c_char) -> i32 {
    // SAFETY: the caller's promises.
    let (Some(engine), Some(command)) = (unsafe { engine.as_ref() }, unsafe { text(command_json) }) else { return 0 };
    guarded(0, || i32::from(engine.engine.send_json(command).is_ok()))
}

/// # Safety
/// `engine` is null, or came from `remvanta_engine_start` and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn remvanta_engine_stop(engine: *mut RemvantaEngine) {
    if engine.is_null() {
        return;
    }
    // SAFETY: made by Box::into_raw in start, and the caller gives it up here.
    let engine = unsafe { Box::from_raw(engine) };
    guarded((), move || engine.engine.shutdown());
}

#[unsafe(no_mangle)]
pub extern "C" fn remvanta_permission_screen() -> i32 {
    guarded(0, || i32::from(permissions::current().screen == "granted"))
}

#[unsafe(no_mangle)]
pub extern "C" fn remvanta_permission_control() -> i32 {
    guarded(0, || i32::from(permissions::current().control == "granted"))
}

#[unsafe(no_mangle)]
pub extern "C" fn remvanta_request_screen() -> i32 {
    guarded(0, || i32::from(permissions::request_screen()))
}

#[unsafe(no_mangle)]
pub extern "C" fn remvanta_request_control() -> i32 {
    guarded(0, || i32::from(permissions::request_control()))
}

/// Copies a key's name into `out` (NUL-terminated). Returns its length, or 0 for no key.
fn key_name(key: Option<&'static remvanta_engine::keys::Key>, out: *mut c_char, capacity: usize) -> i32 {
    let Some(key) = key else { return 0 };
    let name = key.code.as_bytes();
    if out.is_null() || capacity <= name.len() {
        return 0;
    }
    // SAFETY: the caller gave `capacity` writable bytes, and name.len() + 1 fits in them.
    unsafe {
        std::ptr::copy_nonoverlapping(name.as_ptr(), out.cast::<u8>(), name.len());
        *out.add(name.len()) = 0;
    }
    name.len() as i32
}

/// The control channel's name for the key with this Linux evdev number (an X11 or xkb key
/// code minus 8). Writes it into `out`; returns its length, or 0 when there is none.
///
/// # Safety
/// `out` must point to `capacity` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn remvanta_key_from_evdev(number: u16, out: *mut c_char, capacity: usize) -> i32 {
    key_name(remvanta_engine::keys::from_evdev(number), out, capacity)
}

/// The same for a Windows scan code and its "extended" flag.
///
/// # Safety
/// `out` must point to `capacity` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn remvanta_key_from_windows(scan: u16, extended: i32, out: *mut c_char, capacity: usize) -> i32 {
    key_name(remvanta_engine::keys::from_windows(scan, extended != 0), out, capacity)
}
