//! Messages on the signaling WebSocket and on the session's control channel. The signaling
//! shapes follow `contracts/openapi.yaml`; the control channel's follow `contracts/control.md`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_version: Option<u64>,
    pub message_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<Uuid>,
    #[serde(default)]
    pub payload: Value,
}

impl Envelope {
    pub fn new(kind: &str, session_id: Option<Uuid>, payload: impl Serialize) -> Self {
        Envelope {
            v: 1,
            kind: kind.to_owned(),
            session_id,
            event_version: None,
            message_id: Uuid::new_v4(),
            in_reply_to: None,
            payload: serde_json::to_value(payload).unwrap_or(Value::Null),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Person {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedDevice {
    pub device_id: Uuid,
    pub name: String,
    #[serde(default)]
    pub platform: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRequested {
    pub user: Person,
    pub controller: NamedDevice,
    pub requested_capabilities: Vec<String>,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Authorization {
    pub v: u8,
    pub session_id: Uuid,
    pub host_device_id: Uuid,
    pub controller_device_id: Uuid,
    pub capabilities: Vec<String>,
    pub policy_revision: u64,
    pub grant_expires_at: String,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Peer {
    pub device_id: Uuid,
    pub name: String,
    pub public_key: String,
    pub key_fingerprint: String,
    pub verification_code: String,
    pub key_protection: String,
    /// "macos", "windows", "linux" or "browser". Empty from a server older than the browser viewer.
    #[serde(default)]
    pub platform: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IceServer {
    pub urls: Vec<String>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub credential: String,
}

/// What is sent of `crate::UserStatement`: the session and the person come from the rest
/// of the message, so a statement made for another session or person does not verify.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserStatement {
    pub role: String,
    /// When the person last proved a second sign-in step (RFC 3339). Absent for never.
    #[serde(default)]
    pub verified_at: Option<String>,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionAuthorized {
    pub role: String,
    pub authorization: Authorization,
    pub peer: Peer,
    pub user: Person,
    /// The server's signed word on who `user` is. Absent from a server before 0.3.0.
    #[serde(default)]
    pub user_statement: Option<UserStatement>,
    /// True when no person at the host approved this session.
    #[serde(default)]
    pub unattended: bool,
    pub lease_expires_at: String,
    pub lease_renew_seconds: u64,
    pub ice_servers: Vec<IceServer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Binding {
    pub v: u8,
    pub device_id: Uuid,
    pub nonce: String,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RtcDescription {
    pub sdp: String,
    pub binding: Binding,
}

/// The payload of `tunnel.offer` and `tunnel.answer`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelDescription {
    /// Which tunnel of the session this is, from 1.
    pub n: u32,
    /// The sender's key for this tunnel alone.
    pub key: String,
    pub binding: Binding,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RtcIce {
    pub candidate: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdp_mid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdp_mline_index: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionEnded {
    pub state: String,
    pub reason: String,
}
