//! Whether this device goes along with a session the server says is authorized.
//!
//! The server is not trusted to decide alone. It could be wrong, or run by someone who took
//! it over, and it holds the key that signs grants. So this device checks every grant
//! against what it knows itself: who it is, what a person here said yes to, its own switch
//! for unattended access, and the keys it has pinned. One thing it does take from the
//! server, signed: who the person asking is (decision record 0013). Nothing in here talks
//! to anything; the tests play a server that lies.

use std::{
    collections::HashMap,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, anyhow};
use remvanta_protocol::{self as protocol, Grant, Trust, wire};
use uuid::Uuid;

use crate::store::Pin;

/// How a refusal of an unattended session starts, so the caller can tell it from a key problem.
pub(crate) const UNATTENDED_REFUSED: &str = "unattended refused";
/// How old the person's second sign-in step may be for a session nobody here approves:
/// seven days, the limit the server uses for the apps.
pub(crate) const UNATTENDED_PROOF_MAX_AGE: u64 = 7 * 24 * 3600;

/// Far longer than the server waits for an answer.
const REQUEST_LIFE: Duration = Duration::from_secs(600);

/// What a person at this computer was shown for one request, and later what they said yes
/// to. The server's grant has to stay inside it.
pub(crate) struct Asked {
    pub controller: Uuid,
    pub capabilities: Vec<String>,
    pub since: Instant,
}

/// Notes a request the server passes on. False when the person was already shown it and has
/// not answered: the server says it again after every reconnect.
pub(crate) fn note_request(pending: &mut HashMap<Uuid, Asked>, id: Uuid, asked: Asked) -> bool {
    pending.retain(|_, a| a.since.elapsed() < REQUEST_LIFE);
    if pending.contains_key(&id) {
        return false;
    }
    pending.insert(id, asked);
    true
}

/// Takes a person's answer to a request. Gives what is granted, or None when nobody was
/// asked. A yes is remembered, so that the server's grant can be held to it.
pub(crate) fn note_answer(
    pending: &mut HashMap<Uuid, Asked>,
    approved: &mut HashMap<Uuid, Asked>,
    id: Uuid,
    approve: bool,
    capabilities: Vec<String>,
) -> Option<Vec<String>> {
    let asked = pending.remove(&id)?;
    // The person may approve less than was asked, never more.
    let granted: Vec<String> = capabilities.into_iter().filter(|c| asked.capabilities.contains(c)).collect();
    // The last answer counts: a no also withdraws an earlier yes that was lost on its way.
    approved.remove(&id);
    if approve {
        approved.insert(id, Asked { controller: asked.controller, capabilities: granted.clone(), since: Instant::now() });
    }
    Some(granted)
}

/// What this device knows by itself.
pub(crate) struct Here<'a> {
    pub own: Uuid,
    /// The server's grant-signing key, pinned when the server was first set.
    pub signing_key: &'a str,
    pub hosting: bool,
    /// The local switch for unattended access.
    pub unattended_on: bool,
    pub pins: &'a HashMap<Uuid, Pin>,
}

pub(crate) struct Judged {
    pub role: &'static str,
    pub peer: Uuid,
    pub grant: Grant,
    pub peer_key: Vec<u8>,
    pub unattended: bool,
    pub trust: Trust,
    /// The peer was never seen before: pin its key now.
    pub first_seen: bool,
}

pub(crate) fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub(crate) fn unix(timestamp: &str) -> Option<u64> {
    time::OffsetDateTime::parse(timestamp, &time::format_description::well_known::Rfc3339).ok().map(|t| t.unix_timestamp().max(0) as u64)
}

/// `approved`: what a person at this computer said yes to for this session. Without it, a
/// host treats the session as unattended, whatever the server says.
pub(crate) fn judge(id: Uuid, authorized: &wire::SessionAuthorized, approved: Option<&Asked>, here: &Here) -> Result<Judged> {
    let a = &authorized.authorization;
    let grant = Grant {
        session_id: a.session_id,
        host_device_id: a.host_device_id,
        controller_device_id: a.controller_device_id,
        capabilities: a.capabilities.clone(),
        policy_revision: a.policy_revision,
        grant_expiry: unix(&a.grant_expires_at).ok_or_else(|| anyhow!("bad expiry"))?,
    };
    grant.verify(here.signing_key, &a.signature).map_err(|_| anyhow!("the grant is not signed by this server"))?;
    let (role, peer) = match authorized.role.as_str() {
        "host" if grant.host_device_id == here.own => ("host", grant.controller_device_id),
        "controller" if grant.controller_device_id == here.own => ("controller", grant.host_device_id),
        _ => return Err(anyhow!("the grant does not name this device in that role")),
    };
    if a.v != 1 || grant.session_id != id || authorized.peer.device_id != peer || grant.grant_expiry <= now_unix() {
        return Err(anyhow!("the grant does not fit this session"));
    }
    if !grant.capabilities.iter().any(|c| c == "view") {
        return Err(anyhow!("a grant without view"));
    }
    let peer_key = protocol::decode(&authorized.peer.public_key).map_err(|_| anyhow!("bad peer key"))?;
    protocol::parse_public_key(&peer_key).map_err(|_| anyhow!("bad peer key"))?;
    // What the person here said yes to is the limit: that controller, and no capability
    // they did not tick. A grant that names another device or more is not their answer.
    if let (true, Some(yes)) = (role == "host", approved) {
        if grant.controller_device_id != yes.controller {
            return Err(anyhow!("the grant names another controller than the one that was approved here"));
        }
        if grant.capabilities.iter().any(|c| !yes.capabilities.contains(c)) {
            return Err(anyhow!("the grant holds more than was approved here"));
        }
    }
    let unattended = if role == "host" { approved.is_none() } else { authorized.unattended };
    // Nobody here said yes. This computer goes on only when its own switch is on and the
    // server has signed who is asking: a statement made for this session and this person,
    // with a second sign-in step that is recent. Whether that person may use this computer
    // (its group, the policy) is the server's word; see decision record 0013. The same
    // rule holds for an app and for a web browser.
    if role == "host" && unattended {
        if !here.hosting || !here.unattended_on {
            return Err(anyhow!("{UNATTENDED_REFUSED}: the switch is off on this computer"));
        }
        let Some(said) = &authorized.user_statement else {
            return Err(anyhow!("{UNATTENDED_REFUSED}: the server did not say who is asking"));
        };
        let verified_at = said.verified_at.as_deref().and_then(unix).unwrap_or(0);
        let statement = protocol::UserStatement { session_id: id, user_id: authorized.user.id, role: said.role.clone(), verified_at };
        if statement.verify(here.signing_key, &said.signature).is_err() {
            return Err(anyhow!("{UNATTENDED_REFUSED}: the server's word on who is asking is not signed for this session"));
        }
        if verified_at == 0 {
            return Err(anyhow!("{UNATTENDED_REFUSED}: {} never proved a second sign-in step", authorized.user.name));
        }
        if now_unix().saturating_sub(verified_at) > UNATTENDED_PROOF_MAX_AGE {
            return Err(anyhow!("{UNATTENDED_REFUSED}: {} proved a second sign-in step too long ago", authorized.user.name));
        }
    }
    // Pin on first use; afterwards the key must not change without a deliberate action.
    let (trust, first_seen) = match here.pins.get(&peer) {
        Some(pin) if pin.public_key == authorized.peer.public_key => {
            (if pin.verified { Trust::Verified } else { Trust::Unverified }, false)
        }
        Some(_) => return Err(anyhow!("the key of {} has changed", authorized.peer.name)),
        None => (Trust::Unverified, true),
    };
    Ok(Judged { role, peer, grant, peer_key, unattended, trust, first_seen })
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::Signer;
    use protocol::DeviceKey;

    use super::*;

    /// A server that can sign anything it likes: it has the real grant-signing key.
    struct Server {
        key: ed25519_dalek::SigningKey,
        host: Uuid,
        controller: Uuid,
        controller_key: String,
        session: Uuid,
    }

    impl Server {
        fn new() -> Self {
            Server {
                key: ed25519_dalek::SigningKey::from_bytes(&[7; 32]),
                host: Uuid::from_u128(1),
                controller: Uuid::from_u128(2),
                controller_key: protocol::encode(&DeviceKey::generate().unwrap().public_key()),
                session: Uuid::from_u128(9),
            }
        }

        fn public(&self) -> String {
            protocol::encode(self.key.verifying_key().as_bytes())
        }

        /// What the host is sent. `change` lets a test make the server lie before it signs.
        fn says(&self, capabilities: &[&str], change: impl FnOnce(&mut wire::SessionAuthorized)) -> wire::SessionAuthorized {
            let expires = time::OffsetDateTime::from_unix_timestamp(now_unix() as i64 + 3600).unwrap();
            let mut said = wire::SessionAuthorized {
                role: "host".into(),
                authorization: wire::Authorization {
                    v: 1,
                    session_id: self.session,
                    host_device_id: self.host,
                    controller_device_id: self.controller,
                    capabilities: capabilities.iter().map(|c| c.to_string()).collect(),
                    policy_revision: 3,
                    grant_expires_at: expires.format(&time::format_description::well_known::Rfc3339).unwrap(),
                    signature: String::new(),
                },
                peer: wire::Peer {
                    device_id: self.controller,
                    name: "Laptop".into(),
                    public_key: self.controller_key.clone(),
                    key_fingerprint: String::new(),
                    verification_code: String::new(),
                    key_protection: "software".into(),
                    platform: "macos".into(),
                },
                user: wire::Person { id: Uuid::from_u128(5), name: "Sam".into() },
                user_statement: None,
                unattended: false,
                lease_expires_at: String::new(),
                lease_renew_seconds: 10,
                ice_servers: Vec::new(),
            };
            change(&mut said);
            let a = &said.authorization;
            let grant = Grant {
                session_id: a.session_id,
                host_device_id: a.host_device_id,
                controller_device_id: a.controller_device_id,
                capabilities: a.capabilities.clone(),
                policy_revision: a.policy_revision,
                grant_expiry: unix(&a.grant_expires_at).unwrap_or(0),
            };
            said.authorization.signature = protocol::encode(&self.key.sign(&grant.message()).to_bytes());
            said
        }
    }

    impl Server {
        /// Adds the server's word on who asked, signed for `session`: their role, and a
        /// second sign-in step proved `age` seconds ago (None: never).
        fn stating(&self, mut said: wire::SessionAuthorized, session: Uuid, role: &str, age: Option<u64>) -> wire::SessionAuthorized {
            let verified_at = age.map(|age| now_unix() - age);
            let statement = protocol::UserStatement {
                session_id: session,
                user_id: said.user.id,
                role: role.into(),
                verified_at: verified_at.unwrap_or(0),
            };
            said.user_statement = Some(wire::UserStatement {
                role: role.into(),
                verified_at: verified_at.map(|at| {
                    time::OffsetDateTime::from_unix_timestamp(at as i64)
                        .unwrap()
                        .format(&time::format_description::well_known::Rfc3339)
                        .unwrap()
                }),
                signature: protocol::encode(&self.key.sign(&statement.message()).to_bytes()),
            });
            said
        }
    }

    const DAY: u64 = 24 * 3600;

    fn pin(key: &str, hosted: bool) -> Pin {
        Pin { public_key: key.to_owned(), name: "Laptop".into(), verified: false, hosted }
    }

    fn yes(controller: Uuid, capabilities: &[&str]) -> Asked {
        Asked { controller, capabilities: capabilities.iter().map(|c| c.to_string()).collect(), since: Instant::now() }
    }

    #[test]
    fn a_request_the_server_repeats_is_put_to_the_person_once() {
        let (id, other, sam, eve) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3), Uuid::from_u128(4));
        let mut pending = HashMap::new();
        assert!(note_request(&mut pending, id, yes(sam, &["view"])));
        assert!(!note_request(&mut pending, id, yes(sam, &["view"])), "the question is still open");
        // What the person sees is what an answer counts for, whatever the server says later.
        assert!(!note_request(&mut pending, id, yes(eve, &["view", "control"])));
        assert_eq!((pending[&id].controller, pending[&id].capabilities.len()), (sam, 1));
        assert!(note_request(&mut pending, other, yes(sam, &["view"])), "another request is another question");
        // Answered, and the answer never arrived: the person is asked again.
        pending.remove(&id);
        assert!(note_request(&mut pending, id, yes(sam, &["view"])));
    }

    #[test]
    fn the_last_answer_to_a_request_is_the_one_that_counts() {
        let (id, sam) = (Uuid::from_u128(1), Uuid::from_u128(3));
        let (mut pending, mut approved) = (HashMap::new(), HashMap::new());
        let say = |words: &[&str]| words.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        assert_eq!(note_answer(&mut pending, &mut approved, id, true, say(&["view"])), None, "nobody was asked");
        note_request(&mut pending, id, yes(sam, &["view"]));
        // No more than was asked.
        assert_eq!(note_answer(&mut pending, &mut approved, id, true, say(&["view", "control"])), Some(say(&["view"])));
        assert_eq!((approved[&id].controller, approved[&id].capabilities.clone()), (sam, say(&["view"])));
        // The yes was lost on its way, the person is asked again and says no.
        note_request(&mut pending, id, yes(sam, &["view"]));
        assert!(note_answer(&mut pending, &mut approved, id, false, Vec::new()).is_some());
        assert!(approved.is_empty(), "the earlier yes is withdrawn");
    }

    fn refused(result: Result<Judged>, because: &str) {
        match result {
            Ok(_) => panic!("accepted, expected a refusal with: {because}"),
            Err(e) => assert!(e.to_string().contains(because), "refused with '{e}', expected: {because}"),
        }
    }

    #[test]
    fn an_honest_grant_is_taken_and_the_peer_is_pinned() {
        let s = Server::new();
        let public = s.public();
        let pins = HashMap::new();
        let here = Here { own: s.host, signing_key: &public, hosting: true, unattended_on: false, pins: &pins };
        let j = judge(s.session, &s.says(&["view", "control"], |_| {}), Some(&yes(s.controller, &["view", "control"])), &here).unwrap();
        assert_eq!((j.role, j.peer, j.unattended, j.first_seen), ("host", s.controller, false, true));
        assert_eq!(j.trust, Trust::Unverified);
    }

    #[test]
    fn the_server_cannot_widen_what_a_person_approved() {
        let s = Server::new();
        let public = s.public();
        let pins = HashMap::new();
        let here = Here { own: s.host, signing_key: &public, hosting: true, unattended_on: false, pins: &pins };
        // More than was ticked.
        refused(
            judge(s.session, &s.says(&["view", "control", "files"], |_| {}), Some(&yes(s.controller, &["view", "control"])), &here),
            "more than was approved",
        );
        // Another computer than the one that was shown.
        let other = Uuid::from_u128(66);
        let swapped = s.says(&["view"], |m| {
            m.authorization.controller_device_id = other;
            m.peer.device_id = other;
        });
        refused(judge(s.session, &swapped, Some(&yes(s.controller, &["view"])), &here), "another controller");
        // Less than was ticked is fine: the policy may allow less.
        assert!(judge(s.session, &s.says(&["view"], |_| {}), Some(&yes(s.controller, &["view", "control"])), &here).is_ok());
    }

    #[test]
    fn the_server_cannot_start_an_unattended_session_by_itself() {
        let s = Server::new();
        let public = s.public();
        let bare = s.says(&["view", "control"], |m| m.unattended = true);
        let said = s.stating(bare.clone(), s.session, "technician", Some(60));
        // A controller this computer has never met: that is no longer asked for.
        let pins = HashMap::new();
        let on = Here { own: s.host, signing_key: &public, hosting: true, unattended_on: true, pins: &pins };
        // The switch here is off.
        let off = Here { own: s.host, signing_key: &public, hosting: true, unattended_on: false, pins: &pins };
        refused(judge(s.session, &said, None, &off), "the switch is off");
        // The server does not say who is asking, or says it for another session.
        refused(judge(s.session, &bare, None, &on), "did not say who is asking");
        refused(
            judge(s.session, &s.stating(bare.clone(), Uuid::from_u128(10), "admin", Some(60)), None, &on),
            "not signed for this session",
        );
        // Its word was changed after it was signed: a higher role, another person.
        let mut promoted = said.clone();
        promoted.user_statement.as_mut().unwrap().role = "owner".into();
        refused(judge(s.session, &promoted, None, &on), "not signed for this session");
        let mut someone_else = said.clone();
        someone_else.user.id = Uuid::from_u128(6);
        refused(judge(s.session, &someone_else, None, &on), "not signed for this session");
        // The second sign-in step is old, or was never done.
        refused(judge(s.session, &s.stating(bare.clone(), s.session, "admin", Some(8 * DAY)), None, &on), "too long ago");
        refused(judge(s.session, &s.stating(bare.clone(), s.session, "owner", None), None, &on), "never proved a second sign-in step");
        // Saying "a person approved it" changes nothing: this computer knows nobody did.
        let lie = s.says(&["view"], |m| m.unattended = false);
        refused(judge(s.session, &lie, None, &off), UNATTENDED_REFUSED);
        refused(judge(s.session, &lie, None, &on), UNATTENDED_REFUSED);
        // All of it true: taken, marked as unattended, whoever in the group asks.
        for role in ["technician", "admin"] {
            let j = judge(s.session, &s.stating(bare.clone(), s.session, role, Some(6 * DAY)), None, &on).unwrap();
            assert!(j.unattended && j.first_seen);
        }
        // Not while this computer is not sharing at all.
        let closed = Here { own: s.host, signing_key: &public, hosting: false, unattended_on: true, pins: &pins };
        refused(judge(s.session, &said, None, &closed), "the switch is off");
    }

    #[test]
    fn the_server_cannot_swap_a_known_computers_key() {
        let s = Server::new();
        let public = s.public();
        let pins = HashMap::from([(s.controller, pin(&s.controller_key, true))]);
        let here = Here { own: s.host, signing_key: &public, hosting: true, unattended_on: true, pins: &pins };
        let attacker = protocol::encode(&DeviceKey::generate().unwrap().public_key());
        let said = s.says(&["view"], |m| m.peer.public_key = attacker.clone());
        refused(judge(s.session, &said, Some(&yes(s.controller, &["view"])), &here), "has changed");
        // Also with nobody here and everything else in order.
        refused(judge(s.session, &s.stating(said.clone(), s.session, "admin", Some(60)), None, &here), "has changed");
        refused(judge(s.session, &s.says(&["view"], |m| m.peer.public_key = "AAAA".into()), None, &here), "bad peer key");
    }

    #[test]
    fn a_browser_may_control_what_was_approved() {
        let s = Server::new();
        let public = s.public();
        let pins = HashMap::new();
        let here = Here { own: s.host, signing_key: &public, hosting: true, unattended_on: false, pins: &pins };
        let browser = |caps: &[&str]| s.says(caps, |m| m.peer.platform = "browser".into());
        let all = ["view", "control", "clipboard"];
        let j = judge(s.session, &browser(&all), Some(&yes(s.controller, &all)), &here).unwrap();
        assert_eq!(j.grant.capabilities, all);
        assert!(!j.unattended);
        // Never more than the person here ticked.
        refused(judge(s.session, &browser(&all), Some(&yes(s.controller, &["view"])), &here), "more than was approved");
    }

    #[test]
    fn a_browser_unattended_follows_the_same_rule() {
        let s = Server::new();
        let public = s.public();
        let pins = HashMap::new();
        let on = Here { own: s.host, signing_key: &public, hosting: true, unattended_on: true, pins: &pins };
        let off = Here { own: s.host, signing_key: &public, hosting: true, unattended_on: false, pins: &pins };
        let bare = s.says(&["view", "control", "clipboard"], |m| {
            m.peer.platform = "browser".into();
            m.unattended = true;
        });
        refused(judge(s.session, &bare, None, &on), "did not say who is asking");
        let said = s.stating(bare.clone(), s.session, "technician", Some(60));
        refused(judge(s.session, &said, None, &off), "the switch is off");
        refused(judge(s.session, &s.stating(bare, s.session, "technician", Some(8 * DAY)), None, &on), "too long ago");
        assert!(judge(s.session, &said, None, &on).unwrap().unattended);
    }

    #[test]
    fn grants_that_do_not_fit_are_refused() {
        let s = Server::new();
        let public = s.public();
        let pins = HashMap::new();
        let here = Here { own: s.host, signing_key: &public, hosting: true, unattended_on: false, pins: &pins };
        let ok = yes(s.controller, &["view", "control"]);
        // Signed by another key than the one pinned for this server.
        let mut forged = s.says(&["view"], |_| {});
        let other = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
        forged.authorization.signature = protocol::encode(&other.sign(b"anything").to_bytes());
        refused(judge(s.session, &forged, Some(&ok), &here), "not signed by this server");
        // Changed after it was signed.
        let mut edited = s.says(&["view"], |_| {});
        edited.authorization.capabilities.push("control".into());
        refused(judge(s.session, &edited, Some(&ok), &here), "not signed by this server");
        // For another session, for another host, in the wrong role, expired, an unknown version, without view.
        refused(judge(Uuid::from_u128(10), &s.says(&["view"], |_| {}), Some(&ok), &here), "does not fit this session");
        refused(
            judge(s.session, &s.says(&["view"], |m| m.authorization.host_device_id = Uuid::from_u128(77)), Some(&ok), &here),
            "does not name this device",
        );
        refused(judge(s.session, &s.says(&["view"], |m| m.role = "controller".into()), Some(&ok), &here), "does not name this device");
        refused(
            judge(s.session, &s.says(&["view"], |m| m.authorization.grant_expires_at = "2001-01-01T00:00:00Z".into()), Some(&ok), &here),
            "does not fit this session",
        );
        refused(judge(s.session, &s.says(&["view"], |m| m.authorization.v = 2), Some(&ok), &here), "does not fit this session");
        refused(judge(s.session, &s.says(&["control"], |_| {}), Some(&ok), &here), "without view");
        refused(
            judge(s.session, &s.says(&["view"], |m| m.peer.device_id = Uuid::from_u128(88)), Some(&ok), &here),
            "does not fit this session",
        );
    }

    #[test]
    fn a_controller_checks_its_grant_too() {
        let s = Server::new();
        let public = s.public();
        let host_key = protocol::encode(&DeviceKey::generate().unwrap().public_key());
        let as_controller = |change: &dyn Fn(&mut wire::SessionAuthorized)| {
            s.says(&["view"], |m| {
                m.role = "controller".into();
                m.peer.device_id = s.host;
                m.peer.public_key = host_key.clone();
                change(m);
            })
        };
        let pins = HashMap::new();
        let here = Here { own: s.controller, signing_key: &public, hosting: false, unattended_on: false, pins: &pins };
        let j = judge(s.session, &as_controller(&|_| {}), None, &here).unwrap();
        assert_eq!((j.role, j.peer, j.first_seen), ("controller", s.host, true));
        // A host it knows, shown with another key: someone is in the middle.
        let known = HashMap::from([(s.host, pin(&host_key, false))]);
        let here = Here { own: s.controller, signing_key: &public, hosting: false, unattended_on: false, pins: &known };
        let attacker = protocol::encode(&DeviceKey::generate().unwrap().public_key());
        refused(judge(s.session, &as_controller(&|m| m.peer.public_key = attacker.clone()), None, &here), "has changed");
    }
}
