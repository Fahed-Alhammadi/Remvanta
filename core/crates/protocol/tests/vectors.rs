//! The Rust side of condition 2 of decision record 0005: this implementation and the
//! server's must agree on the fixed vectors in contracts/vectors/signed-messages.json.

use remvanta_protocol::*;
use serde_json::Value;
use uuid::Uuid;

fn vectors() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../contracts/vectors/signed-messages.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("the vectors file"))
        .expect("valid JSON")
}

fn bytes(v: &Value, key: &str) -> Vec<u8> {
    hex::decode(v[key].as_str().unwrap_or_else(|| panic!("{key} missing"))).expect("hex")
}

fn id(v: &Value, key: &str) -> Uuid {
    Uuid::from_slice(&bytes(v, key)).expect("16 bytes")
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .expect("array")
        .iter()
        .map(|s| s.as_str().expect("string").to_owned())
        .collect()
}

fn grant(v: &Value, session: &str, host: &str, controller: &str) -> Grant {
    Grant {
        session_id: id(v, session),
        host_device_id: id(v, host),
        controller_device_id: id(v, controller),
        capabilities: strings(&v["capabilities"]),
        policy_revision: v["policy_revision"].as_u64().unwrap(),
        grant_expiry: v["grant_expiry_unix"].as_u64().unwrap(),
    }
}

#[test]
fn the_device_key_and_what_people_compare() {
    let v = vectors();
    let key = DeviceKey::from_bytes(&bytes(&v, "device_private_key_hex")).unwrap();
    let public = key.public_key();
    assert_eq!(
        encode(&public),
        v["device_public_key_base64url"].as_str().unwrap()
    );
    assert_eq!(
        fingerprint(&public),
        v["device_key_fingerprint_hex"].as_str().unwrap()
    );
    assert_eq!(
        verification_code(&public),
        v["device_verification_code"].as_str().unwrap()
    );
    assert_eq!(key.to_bytes().to_vec(), bytes(&v, "device_private_key_hex"));
}

#[test]
fn the_capability_hash_does_not_depend_on_order() {
    let v = vectors();
    let want = bytes(&v["capability_hash"], "sha256_hex");
    assert_eq!(
        capability_hash(&strings(&v["capability_hash"]["capabilities"])).to_vec(),
        want
    );
    assert_eq!(
        capability_hash(&["clipboard", "view", "control"]).to_vec(),
        want
    );
}

#[test]
fn enrollment_and_device_sign_in() {
    let v = vectors();
    let key = DeviceKey::from_bytes(&bytes(&v, "device_private_key_hex")).unwrap();
    let public = key.public_key();

    let e = &v["enroll"];
    let message = enroll_message(
        e["enrollment_code"].as_str().unwrap(),
        &bytes(e, "nonce_hex"),
        &public,
    );
    assert_eq!(message, bytes(e, "message_hex"));
    // Lower case and other spacing give the same bytes, as on the server.
    assert_eq!(
        enroll_message("abcd efgh-2345-qrst-uvwx", &bytes(e, "nonce_hex"), &public),
        message
    );
    verify_signature(
        &public,
        &message,
        e["signature_base64url"].as_str().unwrap(),
    )
    .expect("the server's signature over enroll");

    let a = &v["device_auth"];
    let message = device_auth_message(id(a, "device_id_hex"), &bytes(a, "nonce_hex"));
    assert_eq!(message, bytes(a, "message_hex"));
    verify_signature(
        &public,
        &message,
        a["signature_base64url"].as_str().unwrap(),
    )
    .expect("the Go signature over device-auth");

    // And the other way round: what this side signs must verify.
    let own = key.sign(&message);
    verify_signature(&public, &message, &own).unwrap();
    assert_eq!(decode(&own).unwrap().len(), 64);
    assert_eq!(
        verify_signature(&public, b"another message", &own),
        Err(Error::Signature)
    );
}

#[test]
fn the_servers_grant() {
    let v = vectors();
    let a = &v["authorization"];
    let g = grant(
        a,
        "session_id_hex",
        "host_device_id_hex",
        "controller_device_id_hex",
    );
    assert_eq!(g.message(), bytes(a, "message_hex"));
    let key = v["server_signing_key_base64url"].as_str().unwrap();
    let signature = a["signature_base64url"].as_str().unwrap();
    g.verify(key, signature)
        .expect("the server's Ed25519 signature");

    let mut more = g.clone();
    more.capabilities.push("files".into());
    assert_eq!(more.verify(key, signature), Err(Error::Signature));
    let mut longer = g.clone();
    longer.grant_expiry += 1;
    assert_eq!(longer.verify(key, signature), Err(Error::Signature));
}

fn sdp(fingerprint: &[u8]) -> String {
    let pairs: Vec<String> = fingerprint.iter().map(|b| format!("{b:02X}")).collect();
    format!(
        "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\ns=-\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=fingerprint:sha-256 {}\r\na=setup:actpass\r\n",
        pairs.join(":")
    )
}

#[test]
fn the_peer_binding_and_every_way_it_must_fail() {
    let v = vectors();
    let p = &v["peer_binding"];
    let g = grant(
        p,
        "session_id_hex",
        "signer_device_id_hex",
        "peer_device_id_hex",
    );
    let (signer, peer) = (id(p, "signer_device_id_hex"), id(p, "peer_device_id_hex"));
    let fingerprint: [u8; 32] = bytes(p, "dtls_fingerprint_hex").try_into().unwrap();
    let signer_nonce: [u8; 32] = bytes(p, "signer_nonce_hex").try_into().unwrap();
    let peer_nonce: [u8; 32] = bytes(p, "peer_nonce_hex").try_into().unwrap();
    let binding = PeerBinding {
        role: Role::Offer,
        grant: &g,
        signer_device_id: signer,
        peer_device_id: peer,
        dtls_fingerprint: fingerprint,
        signer_nonce,
        peer_nonce,
    };
    assert_eq!(binding.message(), bytes(p, "message_hex"));

    let key = DeviceKey::from_bytes(&bytes(&v, "device_private_key_hex")).unwrap();
    let public = key.public_key();
    let signature = p["signature_base64url"].as_str().unwrap();
    verify_signature(&public, &binding.message(), signature)
        .expect("the Go signature over the binding");

    // The receiving side's view: it is `peer`, the signer is `signer`.
    let wire = wire::Binding {
        v: 1,
        device_id: signer,
        nonce: encode(&signer_nonce),
        signature: signature.to_owned(),
    };
    let check = || BindingCheck {
        grant: &g,
        role: Role::Offer,
        own_device_id: peer,
        peer_device_id: signer,
        peer_public_key: &public,
        own_nonce: peer_nonce,
        peer_nonce: signer_nonce,
        now: 1_700_000_000,
    };
    let offer = sdp(&fingerprint);
    check().verify(&offer, &wire).expect("a correct offer");

    // A different certificate in the description (a swapped fingerprint).
    let mut other = fingerprint;
    other[0] ^= 1;
    assert_eq!(check().verify(&sdp(&other), &wire), Err(Error::Signature));
    // The same signature presented as an answer.
    assert_eq!(
        BindingCheck {
            role: Role::Answer,
            ..check()
        }
        .verify(&offer, &wire),
        Err(Error::Signature)
    );
    // An old offer: this side's nonce is new.
    assert_eq!(
        BindingCheck {
            own_nonce: [9; 32],
            ..check()
        }
        .verify(&offer, &wire),
        Err(Error::Signature)
    );
    // The signer's nonce is not the one from rtc.hello.
    assert!(matches!(
        BindingCheck {
            peer_nonce: [9; 32],
            ..check()
        }
        .verify(&offer, &wire),
        Err(Error::Check(_))
    ));
    // Another session, more capabilities, a newer policy.
    let mut wrong = g.clone();
    wrong.session_id = Uuid::from_bytes([7; 16]);
    assert_eq!(
        BindingCheck {
            grant: &wrong,
            ..check()
        }
        .verify(&offer, &wire),
        Err(Error::Signature)
    );
    let mut wrong = g.clone();
    wrong.capabilities.push("files".into());
    assert_eq!(
        BindingCheck {
            grant: &wrong,
            ..check()
        }
        .verify(&offer, &wire),
        Err(Error::Signature)
    );
    let mut wrong = g.clone();
    wrong.policy_revision += 1;
    assert_eq!(
        BindingCheck {
            grant: &wrong,
            ..check()
        }
        .verify(&offer, &wire),
        Err(Error::Signature)
    );
    // A binding that names another device, or a device the grant does not name.
    let stranger = Uuid::from_bytes([5; 16]);
    assert!(matches!(
        check().verify(
            &offer,
            &wire::Binding {
                device_id: stranger,
                ..wire.clone()
            }
        ),
        Err(Error::Check(_))
    ));
    assert!(matches!(
        BindingCheck {
            peer_device_id: stranger,
            ..check()
        }
        .verify(&offer, &wire),
        Err(Error::Check(_))
    ));
    // A substituted key.
    let substitute = DeviceKey::generate().unwrap().public_key();
    assert_eq!(
        BindingCheck {
            peer_public_key: &substitute,
            ..check()
        }
        .verify(&offer, &wire),
        Err(Error::Signature)
    );
    // An expired grant, and an unknown version.
    assert!(matches!(
        BindingCheck {
            now: g.grant_expiry,
            ..check()
        }
        .verify(&offer, &wire),
        Err(Error::Check(_))
    ));
    assert!(matches!(
        check().verify(
            &offer,
            &wire::Binding {
                v: 2,
                ..wire.clone()
            }
        ),
        Err(Error::Check(_))
    ));
}

#[test]
fn only_one_sha256_fingerprint_is_accepted() {
    let a = [0x11u8; 32];
    assert_eq!(sdp_fingerprint(&sdp(&a)).unwrap(), a);
    // The same value twice (session level and media level) is one fingerprint.
    assert_eq!(
        sdp_fingerprint(&format!(
            "{}{}",
            sdp(&a),
            "a=fingerprint:SHA-256 ".to_owned() + &"11:".repeat(31) + "11\r\n"
        ))
        .unwrap(),
        a
    );
    assert_eq!(
        sdp_fingerprint(&format!("{}{}", sdp(&a), sdp(&[0x22; 32]))),
        Err(Error::Fingerprint)
    );
    assert_eq!(
        sdp_fingerprint("v=0\r\na=fingerprint:sha-1 AA:BB\r\n"),
        Err(Error::Fingerprint)
    );
    assert_eq!(sdp_fingerprint("v=0\r\n"), Err(Error::Fingerprint));
    assert_eq!(
        sdp_fingerprint("a=fingerprint:sha-256 AA:BB\r\n"),
        Err(Error::Fingerprint)
    );
}

#[test]
fn public_keys_off_the_curve_are_refused() {
    let mut raw = DeviceKey::generate().unwrap().public_key();
    assert!(parse_public_key(&raw).is_ok());
    raw[40] ^= 0xff;
    assert_eq!(parse_public_key(&raw).err(), Some(Error::PublicKey));
    assert_eq!(parse_public_key(&raw[..64]).err(), Some(Error::PublicKey));
    let mut compressed = raw.clone();
    compressed[0] = 0x02;
    assert_eq!(parse_public_key(&compressed).err(), Some(Error::PublicKey));
}
