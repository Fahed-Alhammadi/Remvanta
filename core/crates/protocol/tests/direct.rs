//! The messages two apps sign when they connect without a server. This crate and the Go
//! test in server/internal/secure must agree on contracts/vectors/direct-messages.json.

use remvanta_protocol::{DeviceKey, decode, direct, encode, verify_signature};
use serde_json::{Value, json};
use uuid::Uuid;

const HOST: Uuid = Uuid::from_bytes([0x21; 16]);
const CALLER: Uuid = Uuid::from_bytes([0x42; 16]);
const ON_SERVER: Uuid = Uuid::from_bytes([0x53; 16]);
const HANDSHAKE: [u8; 64] = [0x63; 64];

fn device() -> DeviceKey {
    let key: Vec<u8> = (0x11..0x31).collect();
    DeviceKey::from_bytes(&key).unwrap()
}

fn new_key() -> Vec<u8> {
    DeviceKey::from_bytes(&[0x37; 32]).unwrap().public_key()
}

fn messages() -> [(&'static str, Vec<u8>); 4] {
    [
        ("host", direct::host_message(&HANDSHAKE, HOST)),
        ("caller", direct::caller_message(&HANDSHAKE, CALLER, HOST)),
        ("replaced", direct::replaced_message(HOST, &new_key())),
        ("server", direct::server_message(&HANDSHAKE, HOST, ON_SERVER)),
    ]
}

/// Written once, with REMVANTA_WRITE_DIRECT_VECTORS=<file>, and after that only read.
fn vectors() -> Value {
    if let Ok(file) = std::env::var("REMVANTA_WRITE_DIRECT_VECTORS") {
        let mut all = json!({
            "note": "Test keys only. Length-prefixed fields; see contracts/direct.md. Signatures are r||s over SHA-256 of the message: check them by verifying.",
            "device_public_key_base64url": encode(&device().public_key()),
            "host_device_id_hex": hex::encode(HOST),
            "caller_device_id_hex": hex::encode(CALLER),
            "on_server_device_id_hex": hex::encode(ON_SERVER),
            "handshake_hash_hex": hex::encode(HANDSHAKE),
            "new_public_key_base64url": encode(&new_key()),
        });
        for (name, message) in messages() {
            all[name] = json!({ "message_hex": hex::encode(&message), "signature_base64url": device().sign(&message) });
        }
        std::fs::write(file, serde_json::to_string_pretty(&all).unwrap() + "\n").unwrap();
        return all;
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../contracts/vectors/direct-messages.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("the vectors file")).expect("valid JSON")
}

#[test]
fn the_direct_messages_match_the_vectors() {
    let v = vectors();
    let key = decode(v["device_public_key_base64url"].as_str().unwrap()).unwrap();
    for (name, message) in messages() {
        assert_eq!(hex::encode(&message), v[name]["message_hex"].as_str().unwrap(), "{name}");
        verify_signature(&key, &message, v[name]["signature_base64url"].as_str().unwrap()).expect(name);
    }
}

#[test]
fn a_signature_made_in_one_role_is_no_use_in_another() {
    // The same ids on both sides: only the role's word is different.
    let host = direct::host_message(&HANDSHAKE, HOST);
    let caller = direct::caller_message(&HANDSHAKE, HOST, HOST);
    let signature = device().sign(&host);
    assert!(verify_signature(&device().public_key(), &host, &signature).is_ok());
    assert!(verify_signature(&device().public_key(), &caller, &signature).is_err());
}

#[test]
fn a_signature_is_for_one_connection_only() {
    let signature = device().sign(&direct::host_message(&HANDSHAKE, HOST));
    let other = direct::host_message(&[0x64; 64], HOST);
    assert!(verify_signature(&device().public_key(), &other, &signature).is_err());
}
