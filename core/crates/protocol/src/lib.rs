//! Remvanta's signed messages, as described in `docs/security/peer-binding.md`.
//!
//! This is the second, independent implementation of those messages (the first is the
//! server's, in Go). Both are checked against `contracts/vectors/signed-messages.json`.
//! Nothing here touches the network or the operating system.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use p256::ecdsa::{
    Signature, SigningKey, VerifyingKey,
    signature::{Signer, Verifier},
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub mod direct;
pub mod wire;

pub const LABEL_ENROLL: &str = "remvanta/enroll/v1";
pub const LABEL_DEVICE_AUTH: &str = "remvanta/device-auth/v1";
pub const LABEL_PEER_BINDING: &str = "remvanta/peer-binding/v1";
pub const LABEL_AUTHORIZATION: &str = "remvanta/session-authorization/v1";
pub const LABEL_USER_STATEMENT: &str = "remvanta/user/v1";
pub const LABEL_JOIN_COMMIT: &str = "remvanta/join-commit/v1";
pub const LABEL_JOIN: &str = "remvanta/join/v1";
pub const LABEL_JOIN_CODE: &str = "remvanta/join-code/v1";

/// Length of an uncompressed P-256 point: 0x04, X, Y.
pub const PUBLIC_KEY_SIZE: usize = 65;
pub const NONCE_SIZE: usize = 32;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("not valid base64url")]
    Encoding,
    #[error("the public key must be a 65-byte uncompressed P-256 point")]
    PublicKey,
    #[error("the private key is not a valid P-256 key")]
    PrivateKey,
    #[error("the signature does not verify")]
    Signature,
    #[error("the session description must carry exactly one SHA-256 certificate fingerprint")]
    Fingerprint,
    #[error("the system's random number source failed")]
    Random,
    #[error("{0}")]
    Check(&'static str),
}

pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn decode(text: &str) -> Result<Vec<u8>, Error> {
    URL_SAFE_NO_PAD.decode(text).map_err(|_| Error::Encoding)
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).map_err(|_| Error::Random)?;
    Ok(out)
}

/// The exact bytes that are signed: each field as a 4-byte big-endian length, then its
/// bytes. Nothing is signed as JSON.
pub fn signed_fields(fields: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(fields.iter().map(|f| f.len() + 4).sum());
    for field in fields {
        out.extend_from_slice(&(field.len() as u32).to_be_bytes());
        out.extend_from_slice(field);
    }
    out
}

/// An enrollment code as the server compares it: upper case, without dashes or spaces.
pub fn normalize_code(code: &str) -> String {
    code.chars().filter(|c| !matches!(c, '-' | ' ')).flat_map(char::to_uppercase).collect()
}

pub fn enroll_message(enrollment_code: &str, nonce: &[u8], public_key: &[u8]) -> Vec<u8> {
    let code_hash = sha256(normalize_code(enrollment_code).as_bytes());
    signed_fields(&[LABEL_ENROLL.as_bytes(), &code_hash, nonce, public_key])
}

/// What a computer that asks to be added sends first: it fixes the secret before the server's
/// nonce is known.
pub fn join_commitment(public_key: &[u8], secret: &[u8]) -> [u8; 32] {
    sha256(&signed_fields(&[LABEL_JOIN_COMMIT.as_bytes(), public_key, secret]))
}

/// What it signs when it shows the secret: proof that it holds the key.
pub fn join_message(request_id: Uuid, nonce: &[u8], secret: &[u8], public_key: &[u8]) -> Vec<u8> {
    signed_fields(&[LABEL_JOIN.as_bytes(), request_id.as_bytes(), nonce, secret, public_key])
}

/// The code a person compares on the computer and on the server's web page: `4827 - 1935`.
/// Neither side can choose it, because each fixed its part before it saw the other's.
pub fn join_code(server_key: &[u8], public_key: &[u8], secret: &[u8], nonce: &[u8]) -> String {
    let hash = sha256(&signed_fields(&[LABEL_JOIN_CODE.as_bytes(), server_key, public_key, secret, nonce]));
    let number = u64::from_be_bytes(hash[..8].try_into().expect("eight bytes")) % 100_000_000;
    format!("{:04} - {:04}", number / 10_000, number % 10_000)
}

pub fn device_auth_message(device_id: Uuid, nonce: &[u8]) -> Vec<u8> {
    signed_fields(&[LABEL_DEVICE_AUTH.as_bytes(), device_id.as_bytes(), nonce])
}

/// SHA-256 of the capability names, sorted, joined with a newline.
pub fn capability_hash<S: AsRef<str>>(capabilities: &[S]) -> [u8; 32] {
    let mut sorted: Vec<&str> = capabilities.iter().map(AsRef::as_ref).collect();
    sorted.sort_unstable();
    sha256(sorted.join("\n").as_bytes())
}

/// What the server signs when it grants a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub session_id: Uuid,
    pub host_device_id: Uuid,
    pub controller_device_id: Uuid,
    pub capabilities: Vec<String>,
    pub policy_revision: u64,
    /// Unix seconds.
    pub grant_expiry: u64,
}

impl Grant {
    pub fn message(&self) -> Vec<u8> {
        signed_fields(&[
            LABEL_AUTHORIZATION.as_bytes(),
            self.session_id.as_bytes(),
            self.host_device_id.as_bytes(),
            self.controller_device_id.as_bytes(),
            &capability_hash(&self.capabilities),
            &self.policy_revision.to_be_bytes(),
            &self.grant_expiry.to_be_bytes(),
        ])
    }

    /// Checks the server's Ed25519 signature over this grant.
    pub fn verify(&self, server_signing_key: &str, signature: &str) -> Result<(), Error> {
        verify_server(server_signing_key, &self.message(), signature)
    }
}

fn verify_server(server_signing_key: &str, message: &[u8], signature: &str) -> Result<(), Error> {
    let key: [u8; 32] = decode(server_signing_key)?.try_into().map_err(|_| Error::PublicKey)?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(&key).map_err(|_| Error::PublicKey)?;
    let signature: [u8; 64] = decode(signature)?.try_into().map_err(|_| Error::Signature)?;
    key.verify_strict(message, &ed25519_dalek::Signature::from_bytes(&signature)).map_err(|_| Error::Signature)
}

/// The server's signed word on who asked for a session: the person, their role, and when
/// they last proved a second step. It names the session, so it is no use in another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserStatement {
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub role: String,
    /// Unix seconds; 0 when the person never proved a second step.
    pub verified_at: u64,
}

impl UserStatement {
    pub fn message(&self) -> Vec<u8> {
        signed_fields(&[
            LABEL_USER_STATEMENT.as_bytes(),
            self.session_id.as_bytes(),
            self.user_id.as_bytes(),
            self.role.as_bytes(),
            &self.verified_at.to_be_bytes(),
        ])
    }

    /// Checks the server's Ed25519 signature over this statement.
    pub fn verify(&self, server_signing_key: &str, signature: &str) -> Result<(), Error> {
        verify_server(server_signing_key, &self.message(), signature)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Offer,
    Answer,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Offer => "offer",
            Role::Answer => "answer",
        }
    }
}

/// What one endpoint signs to tie its WebRTC certificate to the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerBinding<'a> {
    pub role: Role,
    pub grant: &'a Grant,
    pub signer_device_id: Uuid,
    pub peer_device_id: Uuid,
    pub dtls_fingerprint: [u8; 32],
    pub signer_nonce: [u8; NONCE_SIZE],
    pub peer_nonce: [u8; NONCE_SIZE],
}

impl PeerBinding<'_> {
    pub fn message(&self) -> Vec<u8> {
        signed_fields(&[
            LABEL_PEER_BINDING.as_bytes(),
            self.role.as_str().as_bytes(),
            self.grant.session_id.as_bytes(),
            self.signer_device_id.as_bytes(),
            self.peer_device_id.as_bytes(),
            &capability_hash(&self.grant.capabilities),
            &self.grant.policy_revision.to_be_bytes(),
            &self.grant.grant_expiry.to_be_bytes(),
            &self.dtls_fingerprint,
            &self.signer_nonce,
            &self.peer_nonce,
        ])
    }
}

/// SHA-256 of the raw public key, as hex.
pub fn fingerprint(public_key: &[u8]) -> String {
    hex::encode(sha256(public_key))
}

/// What two people compare: the first 100 bits of the fingerprint as five groups of four
/// base32 characters.
pub fn verification_code(public_key: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let sum = sha256(public_key);
    let mut bits = 0u32;
    let mut have = 0;
    let mut out = String::with_capacity(24);
    let mut count = 0;
    for byte in &sum[..13] {
        bits = (bits << 8) | u32::from(*byte);
        have += 8;
        while have >= 5 && count < 20 {
            have -= 5;
            if count > 0 && count % 4 == 0 {
                out.push('-');
            }
            out.push(ALPHABET[((bits >> have) & 31) as usize] as char);
            count += 1;
        }
    }
    out
}

/// Checks that bytes are an uncompressed P-256 point that is on the curve.
pub fn parse_public_key(raw: &[u8]) -> Result<VerifyingKey, Error> {
    if raw.len() != PUBLIC_KEY_SIZE || raw[0] != 0x04 {
        return Err(Error::PublicKey);
    }
    VerifyingKey::from_sec1_bytes(raw).map_err(|_| Error::PublicKey)
}

/// Checks an r||s signature (64 bytes, base64url) over SHA-256 of the message.
pub fn verify_signature(public_key: &[u8], message: &[u8], signature: &str) -> Result<(), Error> {
    let key = parse_public_key(public_key)?;
    let raw = decode(signature).map_err(|_| Error::Signature)?;
    let signature = Signature::from_slice(&raw).map_err(|_| Error::Signature)?;
    key.verify(message, &signature).map_err(|_| Error::Signature)
}

/// A device's P-256 key held in memory. Where the bytes are kept between runs is the
/// platform's business (see the engine's identity store).
pub struct DeviceKey(SigningKey);

impl DeviceKey {
    pub fn generate() -> Result<Self, Error> {
        loop {
            // A random 32-byte value is a valid key except with negligible probability.
            if let Ok(key) = Self::from_bytes(&random::<32>()?) {
                return Ok(key);
            }
        }
    }

    pub fn from_bytes(private_key: &[u8]) -> Result<Self, Error> {
        SigningKey::from_slice(private_key).map(Self).map_err(|_| Error::PrivateKey)
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes().into()
    }

    /// The 65-byte uncompressed public point.
    pub fn public_key(&self) -> Vec<u8> {
        self.0.verifying_key().to_sec1_point(false).as_bytes().to_vec()
    }

    /// Signs SHA-256 of the message; returns r||s as base64url.
    pub fn sign(&self, message: &[u8]) -> String {
        let signature: Signature = self.0.sign(message);
        encode(&signature.to_bytes())
    }
}

/// Reads the one SHA-256 certificate fingerprint from a session description. A description
/// with another algorithm, or with two different fingerprints, is refused.
pub fn sdp_fingerprint(sdp: &str) -> Result<[u8; 32], Error> {
    let mut found: Option<[u8; 32]> = None;
    for line in sdp.lines() {
        let Some(value) = line.trim().strip_prefix("a=fingerprint:") else {
            continue;
        };
        let (algorithm, hex_pairs) = value.split_once(' ').ok_or(Error::Fingerprint)?;
        if !algorithm.eq_ignore_ascii_case("sha-256") {
            return Err(Error::Fingerprint);
        }
        let bytes = hex::decode(hex_pairs.trim().replace(':', "")).map_err(|_| Error::Fingerprint)?;
        let bytes: [u8; 32] = bytes.try_into().map_err(|_| Error::Fingerprint)?;
        match found {
            Some(earlier) if earlier != bytes => return Err(Error::Fingerprint),
            _ => found = Some(bytes),
        }
    }
    found.ok_or(Error::Fingerprint)
}

/// How far a peer's key is trusted on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    /// Seen before with this key, and a person compared the verification code.
    Verified,
    /// Encrypted, and the key is the one pinned at first use, but nobody compared codes.
    Unverified,
}

/// Everything one side needs to check the other side's offer or answer.
pub struct BindingCheck<'a> {
    pub grant: &'a Grant,
    /// The role the *sender* of the description claims: an offer or an answer.
    pub role: Role,
    pub own_device_id: Uuid,
    pub peer_device_id: Uuid,
    /// The key pinned for the peer on this device.
    pub peer_public_key: &'a [u8],
    pub own_nonce: [u8; NONCE_SIZE],
    /// The nonce the peer sent in `rtc.hello`.
    pub peer_nonce: [u8; NONCE_SIZE],
    /// Unix seconds now.
    pub now: u64,
}

impl BindingCheck<'_> {
    /// The checks of "Checks before any media", in order. Any failure means: stop, send
    /// nothing, report PEER_UNVERIFIED.
    pub fn verify(&self, sdp: &str, binding: &wire::Binding) -> Result<(), Error> {
        if binding.v != 1 {
            return Err(Error::Check("unknown binding version"));
        }
        if self.now >= self.grant.grant_expiry {
            return Err(Error::Check("the grant has expired"));
        }
        let ids = [self.grant.host_device_id, self.grant.controller_device_id];
        if !ids.contains(&self.own_device_id) || !ids.contains(&self.peer_device_id) || self.own_device_id == self.peer_device_id {
            return Err(Error::Check("the grant does not name both devices"));
        }
        if binding.device_id != self.peer_device_id {
            return Err(Error::Check("the binding is from another device"));
        }
        let signer_nonce: [u8; NONCE_SIZE] = decode(&binding.nonce)?.try_into().map_err(|_| Error::Check("bad nonce"))?;
        if signer_nonce != self.peer_nonce {
            return Err(Error::Check("the nonce is not the one from rtc.hello"));
        }
        let message = PeerBinding {
            role: self.role,
            grant: self.grant,
            signer_device_id: self.peer_device_id,
            peer_device_id: self.own_device_id,
            dtls_fingerprint: sdp_fingerprint(sdp)?,
            signer_nonce,
            peer_nonce: self.own_nonce,
        }
        .message();
        verify_signature(self.peer_public_key, &message, &binding.signature)
    }
}
