//! What a computer that asks to be added sends, signs and shows. This crate and the Go test in
//! server/internal/secure must agree on contracts/vectors/join-messages.json.

use remvanta_protocol::{decode, join_code, join_commitment, join_message};
use serde_json::Value;
use uuid::Uuid;

#[test]
fn asking_to_join_matches_the_vectors() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../contracts/vectors/join-messages.json");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("the vectors file")).expect("valid JSON");
    let bytes = |name: &str| hex::decode(v[name].as_str().unwrap()).unwrap();
    let key = decode(v["device_public_key_base64url"].as_str().unwrap()).unwrap();
    let (nonce, secret) = (bytes("nonce_hex"), bytes("secret_hex"));
    assert_eq!(join_commitment(&key, &secret).to_vec(), bytes("commitment_hex"));
    assert_eq!(join_message(Uuid::from_slice(&bytes("request_id_hex")).unwrap(), &nonce, &secret, &key), bytes("message_hex"));
    assert_eq!(join_code(&bytes("server_signing_key_hex"), &key, &secret, &nonce), v["code"].as_str().unwrap());
}
