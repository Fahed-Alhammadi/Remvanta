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

    fn delete(&self, handle: &[u8]) {
        let _ = key(4, handle, &[]);
    }
}

/// The key store for the core, or None on a Mac without a Secure Enclave.
pub fn key_store() -> Option<Hardware> {
    // SAFETY: takes nothing and returns a plain value.
    unsafe { remvanta_mac_key_available() }.then(|| Hardware(Arc::new(Enclave)))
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
