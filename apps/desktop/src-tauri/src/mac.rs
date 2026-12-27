//! The Mac's own services, reached through the app's small Swift part (macos/Native.swift):
//! the Secure Enclave for this Mac's device key and the system's login items.

use std::sync::Arc;

use remvanta_engine::{Hardware, KeyStore};

unsafe extern "C" {
    fn remvanta_mac_key_available() -> bool;
    fn remvanta_mac_key(
        operation: i32,
        handle: *const u8,
        handle_length: isize,
        message: *const u8,
        message_length: isize,
        out: *mut u8,
        capacity: isize,
    ) -> i32;
    fn remvanta_mac_login_item(wanted: bool) -> i32;
    fn remvanta_mac_started_at_login() -> bool;
    fn remvanta_mac_old_start_choice() -> i32;
    fn remvanta_mac_unlocked() -> bool;
    fn remvanta_mac_double_click_time() -> f64;
    fn remvanta_mac_round_panel(window: *mut std::ffi::c_void);
    fn remvanta_mac_remember_front();
    fn remvanta_mac_front_again();
}

/// How quick two clicks have to be for a double click, as the person set it in the system.
pub fn double_click_time() -> std::time::Duration {
    // SAFETY: takes nothing and returns a plain value.
    let seconds = unsafe { remvanta_mac_double_click_time() };
    std::time::Duration::try_from_secs_f64(seconds).unwrap_or(std::time::Duration::from_millis(500))
}

/// Gives the panel its round corners, and lets it come to the desktop somebody is on. On the main thread.
pub fn round_panel(window: &tauri::WebviewWindow) {
    if let Ok(window) = window.ns_window() {
        // SAFETY: a window of this app that is there, on the main thread.
        unsafe { remvanta_mac_round_panel(window) };
    }
}

/// Notes which app is in front before the panel comes, so that it can be in front again.
pub fn remember_front() {
    // SAFETY: takes and returns nothing.
    unsafe { remvanta_mac_remember_front() }
}

/// Only that app comes to the front. Hiding this one would also hide the banner and a question.
pub fn front_again() {
    // SAFETY: takes and returns nothing.
    unsafe { remvanta_mac_front_again() }
}

/// The Secure Enclave as the home of the device key.
struct Enclave;

/// One of the four operations of the Swift part. The largest answer is a sealed key, a
/// few hundred bytes.
fn key(operation: i32, handle: &[u8], message: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0u8; 4096];
    // SAFETY: the pointers are valid for the lengths given, and the Swift side writes at
    // most `capacity` bytes to `out`.
    let written = unsafe {
        remvanta_mac_key(
            operation,
            handle.as_ptr(),
            handle.len() as isize,
            message.as_ptr(),
            message.len() as isize,
            out.as_mut_ptr(),
            out.len() as isize,
        )
    };
    let written = usize::try_from(written).ok()?;
    out.truncate(written);
    Some(out)
}

impl KeyStore for Enclave {
    fn create(&self) -> Option<Vec<u8>> {
        key(1, &[], &[])
    }

    fn public_key(&self, handle: &[u8]) -> Option<Vec<u8>> {
        key(2, handle, &[])
    }

    fn sign(&self, handle: &[u8], message: &[u8]) -> Option<Vec<u8>> {
        key(3, handle, message)
    }

    /// The handle is the key itself, sealed for this Mac: nothing stays behind once the core forgets it.
    fn delete(&self, handle: &[u8]) -> bool {
        let _ = key(4, handle, &[]);
        true
    }
}

/// The key store for the core, or None on a Mac without a Secure Enclave.
pub fn key_store() -> Option<Hardware> {
    // SAFETY: takes nothing and returns a plain value.
    unsafe { remvanta_mac_key_available() }.then(|| Hardware(Arc::new(Enclave)))
}

/// Whether the person this app runs for has the screen, unlocked.
pub fn unlocked() -> bool {
    // SAFETY: takes nothing and returns a plain value.
    unsafe { remvanta_mac_unlocked() }
}

/// Registers the app as a login item, or takes that back.
pub fn login_item(wanted: bool) -> std::io::Result<()> {
    // SAFETY: takes and returns plain values.
    match unsafe { remvanta_mac_login_item(wanted) } {
        0 => Ok(()),
        _ => Err(std::io::Error::other("the system refused the login item")),
    }
}

/// Whether the system started the app at sign-in. Ask only while the app is starting.
pub fn started_at_login() -> bool {
    // SAFETY: takes nothing and returns a plain value.
    unsafe { remvanta_mac_started_at_login() }
}

/// The switch "Start when I sign in" as the app before 0.4.0 remembered it, if it was touched.
pub fn old_start_choice() -> Option<bool> {
    // SAFETY: takes nothing and returns a plain value.
    match unsafe { remvanta_mac_old_start_choice() } {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Whether this app's bundle can be replaced without asking anybody: the person may write to
/// it and to its folder, and macOS runs it from its own place, not from a read-only copy (as
/// it does with an app that was never moved out of Downloads). Else the updater would ask for
/// an administrator, and wait for ever on a Mac nobody sits at.
pub fn own_bundle_replaceable(program: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let writable = |path: &std::path::Path| {
        std::ffi::CString::new(path.as_os_str().as_bytes()).is_ok_and(|path| {
            // SAFETY: the path ends in zero and lives through the call.
            unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
        })
    };
    bundle_of(program).is_some_and(|bundle| writable(bundle) && bundle.parent().is_some_and(writable))
}

pub fn bundle_of(program: &std::path::Path) -> Option<&std::path::Path> {
    if program.components().any(|part| part.as_os_str() == "AppTranslocation") {
        return None;
    }
    program
        .parent()
        .filter(|folder| folder.ends_with("Contents/MacOS"))?
        .parent()?
        .parent()
        .filter(|b| b.extension().is_some_and(|e| e == "app"))
}

/// Whether an app that describes itself so (its Info.plist) runs on this version of macOS.
pub fn new_enough(about: &str, system: &str) -> bool {
    let numbers = |text: &str| -> Vec<u64> { text.trim().split('.').map_while(|part| part.parse().ok()).collect() };
    let needs = about
        .split_once("<key>LSMinimumSystemVersion</key>")
        .and_then(|(_, rest)| rest.split_once("<string>"))
        .and_then(|(_, rest)| rest.split_once("</string>"))
        .map(|(version, _)| numbers(version));
    let system = numbers(system);
    needs.is_none_or(|needs| system.is_empty() || system >= needs)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn only_a_bundle_in_its_own_place_is_replaced() {
        assert_eq!(
            bundle_of(Path::new("/Applications/Remvanta.app/Contents/MacOS/remvanta")),
            Some(Path::new("/Applications/Remvanta.app"))
        );
        assert_eq!(bundle_of(Path::new("/private/var/folders/x/AppTranslocation/1/d/Remvanta.app/Contents/MacOS/remvanta")), None);
        assert_eq!(bundle_of(Path::new("/tmp/remvanta")), None);
        assert!(!own_bundle_replaceable(Path::new("/System/Applications/Calculator.app/Contents/MacOS/Calculator")));
    }

    #[test]
    fn a_version_for_a_newer_macos_is_told_apart() {
        let about = "<key>LSMinimumSystemVersion</key>\n\t<string>14.6</string>";
        assert!(new_enough(about, "14.6"));
        assert!(new_enough(about, "27.3.0"));
        assert!(!new_enough(about, "14.5.1"));
        assert!(new_enough("", "14.5"));
    }
}
