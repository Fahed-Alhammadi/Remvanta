//! What two apps sign when they connect to each other without a server
//! (`contracts/direct.md`). Each message holds the hash of the encrypted connection it is
//! sent in, so it is no use in another one.

use uuid::Uuid;

use crate::signed_fields;

pub const LABEL_DIRECT: &str = "remvanta/direct/v1";

/// The computer that was called says who it is.
pub fn host_message(handshake: &[u8], host: Uuid) -> Vec<u8> {
    signed_fields(&[LABEL_DIRECT.as_bytes(), b"host", handshake, host.as_bytes()])
}

/// The computer that calls says who it is, and whom it means to call.
pub fn caller_message(handshake: &[u8], caller: Uuid, host: Uuid) -> Vec<u8> {
    signed_fields(&[LABEL_DIRECT.as_bytes(), b"caller", handshake, caller.as_bytes(), host.as_bytes()])
}

/// A computer's old key names the key that takes its place. Bound to no connection: it is
/// kept and shown to every computer that still knows the old key.
pub fn replaced_message(host: Uuid, new_public_key: &[u8]) -> Vec<u8> {
    signed_fields(&[LABEL_DIRECT.as_bytes(), b"replaced", host.as_bytes(), new_public_key])
}

/// The computer that was called says which computer of a server it is, signed with the key
/// that server knows. It names this one connection and its id here, so that nobody can pass
/// it on as their own.
pub fn server_message(handshake: &[u8], host: Uuid, on_server: Uuid) -> Vec<u8> {
    signed_fields(&[LABEL_DIRECT.as_bytes(), b"server", handshake, host.as_bytes(), on_server.as_bytes()])
}
