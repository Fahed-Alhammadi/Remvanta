//! Who is at each end of a channel: by the password the first time, by keys after that
//! (`contracts/direct.md`).
use std::{net::IpAddr, sync::Arc};

use anyhow::Result;
use remvanta_protocol::{self as protocol, direct, wire};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use uuid::Uuid;

use super::{
    book::{Replaced, Saved, ServerProof},
    channel::Channel,
    password::{CallerLogin, HostLogin, PasswordFile},
};
use crate::devkey::Key;

/// What a session can be asked for.
const CAPABILITIES: [&str; 5] = ["view", "control", "clipboard", "files", "audio"];
/// The longest name of a computer that is shown.
const LONGEST_NAME: usize = 64;
/// Longer than any signature is as text. What is longer is not kept.
const LONGEST_SIGNATURE: usize = 128;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Message {
    HostProof {
        device_id: Uuid,
        public_key: String,
        signature: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaced: Option<Replaced>,
    },
    Login1 {
        data: String,
    },
    Login2 {
        data: String,
    },
    Login3 {
        data: String,
    },
    CallerProof {
        device_id: Uuid,
        public_key: String,
        signature: String,
        name: String,
        platform: String,
        key_protection: String,
        capabilities: Vec<String>,
    },
    Welcome {
        session_id: Uuid,
        name: String,
        platform: String,
        key_protection: String,
        capabilities: Vec<String>,
        /// Unix seconds, by the host's clock.
        expires_at: u64,
        #[serde(default)]
        system: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_server: Option<OnServer>,
        /// The host's own address that this connection came in at.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<IpAddr>,
    },
    Refused {
        code: String,
        #[serde(default)]
        wait: u64,
    },
    Signal {
        envelope: wire::Envelope,
    },
}

/// Which computer of a server the host is, signed with the key that server knows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OnServer {
    device_id: Uuid,
    signature: String,
}

impl OnServer {
    /// `hash`: of the connection it is said in. `host`: this computer's id in direct connections.
    pub fn say(hash: &[u8], host: Uuid, device_id: Uuid, key: &Key) -> Result<OnServer> {
        Ok(OnServer { device_id, signature: key.sign(&direct::server_message(hash, host, device_id))? })
    }
}

/// Why two computers did not come together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    BadAddress,
    NotOwnNetwork,
    NoAnswer,
    /// The other end speaks an older version of this than we do.
    Older,
    Newer,
    WrongPassword,
    /// Seconds to wait.
    TooMany(u64),
    NotKnown,
    Busy,
    /// Another computer than the one that was here before.
    Changed,
    /// The address is this computer's own.
    Itself,
    /// The connection stopped, or said something it should not.
    Broken,
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::BadAddress => "bad_address",
            Refusal::NotOwnNetwork => "not_own_network",
            Refusal::NoAnswer => "no_answer",
            Refusal::Older => "older",
            Refusal::Newer => "newer",
            Refusal::WrongPassword => "wrong_password",
            Refusal::TooMany(_) => "too_many",
            Refusal::NotKnown => "not_known",
            Refusal::Busy => "busy",
            Refusal::Changed => "changed",
            Refusal::Itself => "itself",
            Refusal::Broken => "broken",
        }
    }

    pub fn wait(&self) -> u64 {
        if let Refusal::TooMany(wait) = self { *wait } else { 0 }
    }

    /// What the other end said. Only what a host may say is believed.
    pub(super) fn said(code: &str, wait: u64) -> Refusal {
        match code {
            "wrong_password" => Refusal::WrongPassword,
            "too_many" => Refusal::TooMany(wait.min(3600)),
            "not_known" => Refusal::NotKnown,
            "busy" => Refusal::Busy,
            _ => Refusal::Broken,
        }
    }
}

/// One of the two computers, as it knows itself.
#[derive(Clone)]
pub struct End {
    pub device_id: Uuid,
    pub key: Arc<Key>,
    pub name: String,
    pub platform: String,
    /// What it says it runs, as a server is told it: a Windows PC the service shares says so here.
    pub system: String,
}

/// What the far computer knows while someone is at the door.
pub trait Desk: Send + Sync {
    fn end(&self) -> &End;
    fn replaced(&self) -> Option<Replaced>;
    /// The password's record, and which one it is since the start.
    fn password(&self) -> Option<(u64, PasswordFile)>;
    /// The stored key of a computer that may connect without the password.
    fn key_of(&self, caller: Uuid) -> Option<String>;
    fn may_try(&self, from: IpAddr) -> Result<(), u64>;
    fn began(&self, from: IpAddr);
    fn right(&self, from: IpAddr);
}

pub enum Wanted<'a> {
    /// The computer that was here before.
    Known(&'a Saved),
    /// Whoever knows this password.
    Password(&'a str),
}

#[derive(Debug)]
pub struct Proven {
    pub peer: wire::Peer,
    pub capabilities: Vec<String>,
    /// Caller: what the host says it runs.
    pub system: String,
    pub session_id: Uuid,
    pub expires_at: u64,
    pub by_password: bool,
    /// Host: which password it was (`Desk::password`).
    pub round: u64,
    /// Caller: which computer of a server the host says it is. Not checked yet.
    pub on_server: Option<ServerProof>,
    /// Caller: the host's own address that the call came in at, as it says itself. Another one than was
    /// called means that something in between passes the call on.
    pub at: Option<IpAddr>,
}

/// A name as it may stand in a text.
pub fn clean(name: &str) -> String {
    let name = shown(name);
    if name.is_empty() { "Computer".into() } else { name }
}

/// A text of the other side: one line, not long, nothing that turns the text around.
fn shown(name: &str) -> String {
    let hidden =
        |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let name: String = name.chars().filter(|c| !hidden(*c)).take(LONGEST_NAME).collect();
    name.trim().to_owned()
}

/// A kind of computer this app knows, or nothing.
pub fn platform(text: &str) -> String {
    word(text, &["macos", "windows", "linux"])
}

fn word(text: &str, allowed: &[&str]) -> String {
    if allowed.contains(&text) { text.to_owned() } else { String::new() }
}

fn peer(device_id: Uuid, public_key: String, name: &str, platform: &str, key_protection: &str) -> Result<wire::Peer, Refusal> {
    let raw = protocol::decode(&public_key).map_err(|_| Refusal::Broken)?;
    Ok(wire::Peer {
        device_id,
        name: clean(name),
        key_fingerprint: protocol::fingerprint(&raw),
        verification_code: protocol::verification_code(&raw),
        public_key,
        key_protection: word(key_protection, &["hardware", "software"]),
        platform: self::platform(platform),
    })
}

fn signed_by(public_key: &str, message: &[u8], signature: &str) -> bool {
    protocol::decode(public_key).is_ok_and(|key| protocol::verify_signature(&key, message, signature).is_ok())
}

/// What there is of what was asked for, once each. None without the picture.
fn granted(asked: &[String]) -> Option<Vec<String>> {
    let given: Vec<String> = CAPABILITIES.iter().filter(|c| asked.iter().any(|a| a == *c)).map(|c| (*c).to_owned()).collect();
    given.iter().any(|c| c == "view").then_some(given)
}

fn host_proof(desk: &dyn Desk, hash: &[u8]) -> Result<Message> {
    let end = desk.end();
    Ok(Message::HostProof {
        device_id: end.device_id,
        public_key: protocol::encode(&end.key.public_key()),
        signature: end.key.sign(&direct::host_message(hash, end.device_id))?,
        replaced: desk.replaced(),
    })
}

async fn refuse<S: AsyncRead + AsyncWrite + Unpin>(channel: &mut Channel<S>, refusal: Refusal) -> Refusal {
    let _ = channel.say(&Message::Refused { code: refusal.code().into(), wait: refusal.wait() }).await;
    refusal
}

/// The far computer's side: who is calling? Lets nobody in by itself; `welcome` does.
pub async fn prove_host<S: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut Channel<S>,
    desk: &dyn Desk,
    from: IpAddr,
) -> Result<Proven, Refusal> {
    let hash = channel.hash().to_vec();
    let proof = host_proof(desk, &hash).map_err(|_| Refusal::Broken)?;
    channel.say(&proof).await?;
    let mut message = channel.message().await?;
    let (mut by_password, mut round) = (false, 0);
    if let Message::Login1 { data } = &message {
        if let Err(wait) = desk.may_try(from) {
            return Err(refuse(channel, Refusal::TooMany(wait)).await);
        }
        // From here on it counts as a wrong one until the last message proves otherwise.
        desk.began(from);
        let Some((which, file)) = desk.password() else {
            return Err(refuse(channel, Refusal::WrongPassword).await);
        };
        let first = protocol::decode(data).map_err(|_| Refusal::Broken)?;
        let (login, second) = HostLogin::start(&file, &first, &hash).map_err(|_| Refusal::Broken)?;
        channel.say(&Message::Login2 { data: protocol::encode(&second) }).await?;
        // A caller with a wrong password finds that out itself and leaves here.
        let Message::Login3 { data } = channel.message().await.map_err(|_| Refusal::WrongPassword)? else {
            return Err(Refusal::Broken);
        };
        let last = protocol::decode(&data).map_err(|_| Refusal::Broken)?;
        if login.finish(&last, &hash).is_err() {
            return Err(refuse(channel, Refusal::WrongPassword).await);
        }
        desk.right(from);
        (by_password, round) = (true, which);
        message = channel.message().await?;
    }
    let Message::CallerProof { device_id, public_key, signature, name, platform, key_protection, capabilities } = message else {
        return Err(Refusal::Broken);
    };
    let own = desk.end().device_id;
    if device_id == own || !signed_by(&public_key, &direct::caller_message(&hash, device_id, own), &signature) {
        return Err(Refusal::Broken);
    }
    match desk.key_of(device_id) {
        Some(key) if key == public_key => {}
        // The password brings a new computer in. It does not let one take another's place.
        None if by_password => {}
        Some(_) if by_password => return Err(refuse(channel, Refusal::Broken).await),
        _ => return Err(refuse(channel, Refusal::NotKnown).await),
    }
    Ok(Proven {
        peer: peer(device_id, public_key, &name, &platform, &key_protection)?,
        capabilities: granted(&capabilities).ok_or(Refusal::Broken)?,
        system: String::new(),
        session_id: Uuid::new_v4(),
        expires_at: 0,
        by_password,
        round,
        on_server: None,
        at: None,
    })
}

/// The far computer lets a proven caller in.
pub async fn welcome<S: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut Channel<S>,
    end: &End,
    proven: &Proven,
    expires_at: u64,
    on_server: Option<OnServer>,
    at: Option<IpAddr>,
) -> Result<(), Refusal> {
    let message = Message::Welcome {
        session_id: proven.session_id,
        name: end.name.clone(),
        platform: end.platform.clone(),
        key_protection: end.key.protection().into(),
        capabilities: proven.capabilities.clone(),
        expires_at,
        system: end.system.clone(),
        on_server,
        at,
    };
    channel.say(&message).await
}

/// The far computer turns a proven caller away, because it is taken.
pub async fn turn_away<S: AsyncRead + AsyncWrite + Unpin>(channel: &mut Channel<S>) {
    refuse(channel, Refusal::Busy).await;
}

/// The near computer's side, up to the host's welcome.
pub async fn prove_caller<S: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut Channel<S>,
    me: &End,
    wanted: Wanted<'_>,
    capabilities: &[String],
) -> Result<Proven, Refusal> {
    let hash = channel.hash().to_vec();
    // A host proves itself before it says anything else. A no without a proof is anybody's.
    let Ok(Message::HostProof { device_id, public_key, signature, replaced }) = channel.message().await else {
        return Err(Refusal::Broken);
    };
    let itself = signed_by(&public_key, &direct::host_message(&hash, device_id), &signature);
    let by_password = matches!(wanted, Wanted::Password(_));
    match wanted {
        Wanted::Known(saved) => {
            // Its old key may have named this one.
            let follows = || {
                protocol::decode(&public_key).is_ok_and(|new| {
                    replaced.as_ref().is_some_and(|r| {
                        r.old_public_key == saved.public_key
                            && signed_by(&saved.public_key, &direct::replaced_message(device_id, &new), &r.signature)
                    })
                })
            };
            if !itself || device_id != saved.device_id || !(public_key == saved.public_key || follows()) {
                return Err(Refusal::Changed);
            }
        }
        Wanted::Password(password) => {
            if !itself {
                return Err(Refusal::Broken);
            }
            if device_id == me.device_id {
                return Err(Refusal::Itself);
            }
            let (login, first) = CallerLogin::start(password).map_err(|_| Refusal::Broken)?;
            channel.say(&Message::Login1 { data: protocol::encode(&first) }).await?;
            let Message::Login2 { data } = channel.message().await? else {
                return Err(Refusal::Broken);
            };
            let second = protocol::decode(&data).map_err(|_| Refusal::Broken)?;
            // This also proves the far computer: only one that holds the password's record, at the
            // end of this very channel, gives an answer that fits.
            let last = login.finish(password, &second, &hash).map_err(|_| Refusal::WrongPassword)?;
            channel.say(&Message::Login3 { data: protocol::encode(&last) }).await?;
        }
    }
    let proof = Message::CallerProof {
        device_id: me.device_id,
        public_key: protocol::encode(&me.key.public_key()),
        signature: me.key.sign(&direct::caller_message(&hash, me.device_id, device_id)).map_err(|_| Refusal::Broken)?,
        name: me.name.clone(),
        platform: me.platform.clone(),
        key_protection: me.key.protection().into(),
        capabilities: capabilities.to_vec(),
    };
    channel.say(&proof).await?;
    let Message::Welcome { session_id, name, platform, key_protection, capabilities: given, expires_at, system, on_server, at } =
        channel.message().await?
    else {
        return Err(Refusal::Broken);
    };
    // The host gives what was asked for or less, never something else.
    if given.iter().any(|c| !capabilities.contains(c)) || granted(&given).as_ref() != Some(&given) {
        return Err(Refusal::Broken);
    }
    Ok(Proven {
        peer: peer(device_id, public_key, &name, &platform, &key_protection)?,
        capabilities: given,
        system: shown(&system),
        session_id,
        expires_at,
        by_password,
        round: 0,
        on_server: on_server.filter(|s| s.signature.len() <= LONGEST_SIGNATURE).map(|s| ServerProof {
            device_id: s.device_id,
            hash: protocol::encode(&hash),
            signature: s.signature,
        }),
        at: at.map(super::address::plain),
    })
}

#[cfg(test)]
mod tests {
    use std::{
        net::IpAddr,
        sync::{Arc, Mutex},
    };

    use remvanta_protocol::DeviceKey;
    use tokio::io::{DuplexStream, duplex};

    use super::*;
    use crate::direct::password::make;

    const WORD: &str = "correct horse battery";
    const AT: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 20));
    const FROM: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 9));

    fn end(name: &str) -> End {
        End {
            device_id: Uuid::new_v4(),
            key: Arc::new(Key::Software(DeviceKey::generate().unwrap())),
            name: name.into(),
            platform: "linux".into(),
            system: "Windows 11 (service)".into(),
        }
    }

    struct Host {
        end: End,
        file: PasswordFile,
        replaced: Option<Replaced>,
        callers: Mutex<Vec<(Uuid, String)>>,
        wrong: Mutex<i32>,
        wait: Option<u64>,
        /// The id and key a server knows it by.
        on_server: Option<(Uuid, Key)>,
    }

    impl Host {
        fn new(word: &str) -> Host {
            Host {
                end: end("Office PC"),
                file: make(word).unwrap(),
                replaced: None,
                callers: Default::default(),
                wrong: Default::default(),
                wait: None,
                on_server: None,
            }
        }

        fn saved(&self) -> Saved {
            Saved {
                device_id: self.end.device_id,
                public_key: protocol::encode(&self.end.key.public_key()),
                name: "Office PC".into(),
                platform: "linux".into(),
                address: "192.168.1.20".into(),
                system: String::new(),
                on_server: None,
            }
        }
    }

    impl Desk for Host {
        fn end(&self) -> &End {
            &self.end
        }
        fn replaced(&self) -> Option<Replaced> {
            self.replaced.clone()
        }
        fn password(&self) -> Option<(u64, PasswordFile)> {
            Some((0, self.file.clone()))
        }
        fn key_of(&self, caller: Uuid) -> Option<String> {
            self.callers.lock().unwrap().iter().find(|(id, _)| *id == caller).map(|(_, key)| key.clone())
        }
        fn may_try(&self, _from: IpAddr) -> Result<(), u64> {
            self.wait.map_or(Ok(()), Err)
        }
        fn began(&self, _from: IpAddr) {
            *self.wrong.lock().unwrap() += 1;
        }
        fn right(&self, _from: IpAddr) {
            *self.wrong.lock().unwrap() -= 1;
        }
    }

    async fn channels() -> (Channel<DuplexStream>, Channel<DuplexStream>) {
        let (a, b) = duplex(1 << 18);
        let (caller, host) = tokio::join!(Channel::call(a), Channel::answer(b));
        (caller.unwrap(), host.unwrap())
    }

    fn wants() -> Vec<String> {
        ["view", "control"].map(String::from).to_vec()
    }

    /// Both real sides against each other. The host lets a proven caller in.
    async fn meet(host: &Host, me: &End, wanted: Wanted<'_>) -> (Result<Proven, Refusal>, Result<Proven, Refusal>) {
        let (mut near, mut far) = channels().await;
        let hosting = async {
            let proven = prove_host(&mut far, host, FROM).await?;
            if proven.by_password {
                host.callers.lock().unwrap().push((proven.peer.device_id, proven.peer.public_key.clone()));
            }
            let on_server = host.on_server.as_ref().map(|(id, key)| OnServer::say(far.hash(), host.end.device_id, *id, key).unwrap());
            welcome(&mut far, host.end(), &proven, 1_900_000_000, on_server, Some(AT)).await?;
            Ok(proven)
        };
        // Each side leaves when it is done, as a real one closes its connection.
        let calling = async move { prove_caller(&mut near, me, wanted, &wants()).await };
        tokio::join!(calling, hosting)
    }

    #[tokio::test]
    async fn the_right_password_makes_both_know_each_other_and_then_none_is_needed() {
        let (host, me) = (Host::new(WORD), end("Laptop"));
        let (near, far) = meet(&host, &me, Wanted::Password(WORD)).await;
        let (near, far) = (near.unwrap(), far.unwrap());
        assert_eq!((near.peer.device_id, near.peer.name.as_str()), (host.end.device_id, "Office PC"));
        assert_eq!((far.peer.device_id, far.peer.name.as_str()), (me.device_id, "Laptop"));
        assert_eq!(near.peer.public_key, host.saved().public_key);
        assert_eq!((near.session_id, &near.capabilities, near.expires_at), (far.session_id, &wants(), 1_900_000_000));
        assert!(near.by_password && far.by_password);
        assert_eq!(near.system, "Windows 11 (service)");
        assert_eq!(near.at, Some(AT));
        assert_eq!(*host.wrong.lock().unwrap(), 0);

        let (near, far) = meet(&host, &me, Wanted::Known(&host.saved())).await;
        assert!(!near.unwrap().by_password && !far.unwrap().by_password);
    }

    /// The saved entry a caller has after this meeting.
    fn kept(host: &Host, near: &Proven) -> Saved {
        Saved { on_server: near.on_server.clone(), ..host.saved() }
    }

    fn listed(id: Uuid, key: &Key) -> std::collections::HashMap<Uuid, String> {
        [(id, protocol::encode(&key.public_key()))].into()
    }

    fn server_key() -> Key {
        Key::Software(DeviceKey::generate().unwrap())
    }

    #[tokio::test]
    async fn a_computer_proves_which_one_of_the_server_it_is() {
        let (mut host, me, id) = (Host::new(WORD), end("Laptop"), Uuid::new_v4());
        host.on_server = Some((id, server_key()));
        let keys = listed(id, &host.on_server.as_ref().unwrap().1);
        let near = meet(&host, &me, Wanted::Password(WORD)).await.0.unwrap();
        assert_eq!(kept(&host, &near).on_server(&keys), Some(id));
        // Also without the password, and it survives being written and read.
        let near = meet(&host, &me, Wanted::Known(&host.saved())).await.0.unwrap();
        let text = serde_json::to_string(&kept(&host, &near)).unwrap();
        assert_eq!(serde_json::from_str::<Saved>(&text).unwrap().on_server(&keys), Some(id));
        // No list, or a list with another computer or another key: nothing is believed.
        assert_eq!(kept(&host, &near).on_server(&Default::default()), None);
        assert_eq!(kept(&host, &near).on_server(&listed(Uuid::new_v4(), &server_key())), None);
        assert_eq!(kept(&host, &near).on_server(&listed(id, &server_key())), None);
    }

    #[tokio::test]
    async fn a_computer_on_no_server_says_nothing() {
        let (host, me) = (Host::new(WORD), end("Laptop"));
        assert!(meet(&host, &me, Wanted::Password(WORD)).await.0.unwrap().on_server.is_none());
    }

    #[tokio::test]
    async fn nobody_can_pose_as_another_computer_of_the_server() {
        let (me, id, real) = (end("Laptop"), Uuid::new_v4(), server_key());
        let keys = listed(id, &real);
        // It knows the id, but has only a key of its own.
        let mut liar = Host::new(WORD);
        liar.on_server = Some((id, server_key()));
        let near = meet(&liar, &me, Wanted::Password(WORD)).await.0.unwrap();
        assert_eq!(kept(&liar, &near).on_server(&keys), None);
        // It has what the real one signed for it, as a caller of that one, and passes it on.
        let mut honest = Host::new(WORD);
        honest.on_server = Some((id, real));
        let theirs = meet(&honest, &liar.end, Wanted::Password(WORD)).await.0.unwrap().on_server.unwrap();
        assert_eq!(kept(&honest, &near).on_server(&keys), None);
        let passed_on = Saved { on_server: Some(theirs.clone()), ..liar.saved() };
        assert_eq!(passed_on.on_server(&keys), None, "it was signed for another direct id");
        let hash = near.on_server.unwrap().hash;
        let here = Saved { on_server: Some(ServerProof { hash, ..theirs }), ..honest.saved() };
        assert_eq!(here.on_server(&keys), None, "it was signed in another connection");
    }

    #[test]
    fn an_older_welcome_and_an_older_entry_are_read() {
        let old = r#"{"t":"welcome","session_id":"00000000-0000-0000-0000-000000000001","name":"a","platform":"linux","key_protection":"software","capabilities":["view"],"expires_at":1}"#;
        assert!(matches!(serde_json::from_str(old).unwrap(), Message::Welcome { on_server: None, at: None, .. }));
        let old = r#"{"device_id":"00000000-0000-0000-0000-000000000001","public_key":"k","name":"a","platform":"linux","address":"192.168.1.20"}"#;
        assert!(serde_json::from_str::<Saved>(old).unwrap().on_server.is_none());
    }

    #[tokio::test]
    async fn this_computers_own_address_is_told() {
        let host = Host::new(WORD);
        let me = host.end.clone();
        assert_eq!(meet(&host, &me, Wanted::Password(WORD)).await.0.err(), Some(Refusal::Itself));
        assert_eq!(*host.wrong.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn a_wrong_password_is_refused_and_counted() {
        let host = Host::new(WORD);
        let (near, far) = meet(&host, &end("Laptop"), Wanted::Password("wrong horse battery")).await;
        assert_eq!(near.err(), Some(Refusal::WrongPassword));
        assert!(far.is_err());
        assert_eq!(*host.wrong.lock().unwrap(), 1);
        assert!(host.callers.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_attempt_that_stops_half_way_is_counted() {
        let host = Host::new(WORD);
        let (mut near, mut far) = channels().await;
        let caller = async {
            near.message().await.unwrap();
            let (_, first) = CallerLogin::start(WORD).unwrap();
            near.say(&Message::Login1 { data: protocol::encode(&first) }).await.unwrap();
            assert!(matches!(near.message().await, Ok(Message::Login2 { .. })));
            drop(near);
        };
        let ((), far) = tokio::join!(caller, prove_host(&mut far, &host, FROM));
        assert!(far.is_err());
        assert_eq!(*host.wrong.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn no_password_is_tried_while_the_address_waits_but_a_known_computer_gets_in() {
        let mut host = Host::new(WORD);
        let me = end("Laptop");
        host.callers.lock().unwrap().push((me.device_id, protocol::encode(&me.key.public_key())));
        host.wait = Some(321);
        let (near, _) = meet(&host, &end("Other"), Wanted::Password(WORD)).await;
        assert_eq!(near.err(), Some(Refusal::TooMany(321)));
        assert_eq!(*host.wrong.lock().unwrap(), 0, "waiting is not another wrong attempt");
        assert!(meet(&host, &me, Wanted::Known(&host.saved())).await.0.is_ok());
    }

    #[tokio::test]
    async fn a_no_before_the_proof_is_nobodys_word() {
        let (host, me) = (Host::new(WORD), end("Laptop"));
        for code in ["not_known", "busy", "too_many", "wrong_password"] {
            let (mut near, mut far) = channels().await;
            far.say(&Message::Refused { code: code.into(), wait: 5 }).await.unwrap();
            assert_eq!(prove_caller(&mut near, &me, Wanted::Known(&host.saved()), &wants()).await.err(), Some(Refusal::Broken), "{code}");
        }
        // After it, it is the computer's own.
        assert_eq!(meet(&host, &me, Wanted::Known(&host.saved())).await.0.err(), Some(Refusal::NotKnown));
    }

    #[tokio::test]
    async fn a_false_host_learns_nothing() {
        // It has a record of its own, and keeps all it is sent.
        let (host, me) = (Host::new("not that password"), end("Laptop"));
        let (mut near, mut far) = channels().await;
        let false_host = async {
            far.say(&host_proof(&host, far.hash()).unwrap()).await.unwrap();
            let first = far.receive().await.unwrap();
            let Ok(Message::Login1 { data }) = serde_json::from_slice(&first) else { panic!("not a login") };
            let (_, second) = HostLogin::start(&host.file, &protocol::decode(&data).unwrap(), far.hash()).unwrap();
            far.say(&Message::Login2 { data: protocol::encode(&second) }).await.unwrap();
            let after = tokio::time::timeout(std::time::Duration::from_millis(200), far.receive()).await;
            (String::from_utf8(first).unwrap(), after.is_ok_and(|r| r.is_ok()))
        };
        let caller = async {
            let result = prove_caller(&mut near, &me, Wanted::Password(WORD), &wants()).await;
            (result, near)
        };
        let ((result, _near), (first, more)) = tokio::join!(caller, false_host);
        assert_eq!(result.err(), Some(Refusal::WrongPassword));
        assert!(!more, "nothing after the password failed");
        for secret in [WORD, "Laptop", &me.device_id.to_string(), &protocol::encode(&me.key.public_key())] {
            assert!(!first.contains(secret), "{secret}");
        }
    }

    /// Someone in the middle, with a channel to each side, who passes every message on.
    async fn relayed(host: &Host, me: &End, wanted: Wanted<'_>) -> (Result<Proven, Refusal>, Result<Proven, Refusal>) {
        let ((mut near, mut middle_near), (mut middle_far, mut far)) = (channels().await, channels().await);
        let middle = async move {
            loop {
                let Ok(said) = middle_far.receive().await else { return };
                if middle_near.send(&said).await.is_err() {
                    return;
                }
                let Ok(said) = middle_near.receive().await else { return };
                if middle_far.send(&said).await.is_err() {
                    return;
                }
            }
        };
        let near = async move { prove_caller(&mut near, me, wanted, &wants()).await };
        let far = async move { prove_host(&mut far, host, FROM).await };
        let (near, far, ()) = tokio::join!(near, far, middle);
        (near, far)
    }

    #[tokio::test]
    async fn a_proof_passed_on_to_another_channel_is_refused() {
        let (host, me) = (Host::new(WORD), end("Laptop"));
        host.callers.lock().unwrap().push((me.device_id, protocol::encode(&me.key.public_key())));
        let saved = host.saved();
        let (near, far) = relayed(&host, &me, Wanted::Known(&saved)).await;
        assert!(near.is_err() && far.is_err());
        let (near, far) = relayed(&host, &me, Wanted::Password(WORD)).await;
        assert!(near.is_err() && far.is_err());
    }

    #[tokio::test]
    async fn a_password_passed_on_behind_a_false_name_is_refused() {
        // The middle proves its own key to the caller and passes only the password on.
        let (host, middle, me) = (Host::new(WORD), Host::new(WORD), end("Laptop"));
        let ((mut near, mut middle_near), (mut middle_far, mut far)) = (channels().await, channels().await);
        let between = async move {
            middle_far.message().await.unwrap();
            middle_near.say(&host_proof(&middle, middle_near.hash()).unwrap()).await.unwrap();
            let first = middle_near.receive().await.unwrap();
            middle_far.send(&first).await.unwrap();
            let second = middle_far.receive().await.unwrap();
            middle_near.send(&second).await.unwrap();
            assert!(middle_near.receive().await.is_err());
        };
        let near = async move { prove_caller(&mut near, &me, Wanted::Password(WORD), &wants()).await };
        let far = async { prove_host(&mut far, &host, FROM).await };
        let (near, far, ()) = tokio::join!(near, far, between);
        assert_eq!(near.err(), Some(Refusal::WrongPassword));
        assert!(far.is_err());
    }

    #[tokio::test]
    async fn a_host_with_another_key_or_id_is_not_the_same_computer() {
        let (host, me) = (Host::new(WORD), end("Laptop"));
        let mut other_key = host.saved();
        other_key.public_key = Host::new(WORD).saved().public_key;
        let mut other_id = host.saved();
        other_id.device_id = Uuid::new_v4();
        for saved in [other_key, other_id] {
            let (mut near, mut far) = channels().await;
            let me = me_of(&me);
            let caller = async move {
                let result = prove_caller(&mut near, &me_of(&me), Wanted::Known(&saved), &wants()).await;
                drop(near);
                result
            };
            let hosting = async {
                far.say(&host_proof(&host, far.hash()).unwrap()).await.unwrap();
                far.receive().await
            };
            let (near, after) = tokio::join!(caller, hosting);
            assert_eq!(near.err(), Some(Refusal::Changed));
            assert!(after.is_err(), "nothing is said to a computer that is not the one");
        }
    }

    fn me_of(end: &End) -> End {
        end.clone()
    }

    #[tokio::test]
    async fn a_replaced_key_is_taken_only_with_the_old_keys_word() {
        let me = end("Laptop");
        let mut host = Host::new(WORD);
        host.callers.lock().unwrap().push((me.device_id, protocol::encode(&me.key.public_key())));
        let old = DeviceKey::generate().unwrap();
        let mut saved = host.saved();
        saved.public_key = protocol::encode(&old.public_key());
        let word = |by: &DeviceKey, id: Uuid| {
            Some(Replaced {
                old_public_key: protocol::encode(&old.public_key()),
                signature: by.sign(&direct::replaced_message(id, &host.end.key.public_key())),
            })
        };
        let (good, forged, for_another) =
            (word(&old, host.end.device_id), word(&DeviceKey::generate().unwrap(), host.end.device_id), word(&old, Uuid::new_v4()));
        host.replaced = good;
        let near = meet(&host, &me, Wanted::Known(&saved)).await.0.unwrap();
        assert_eq!(near.peer.public_key, host.saved().public_key);
        for bad in [forged, for_another, None] {
            host.replaced = bad;
            assert_eq!(meet(&host, &me, Wanted::Known(&saved)).await.0.err(), Some(Refusal::Changed));
        }
    }

    #[tokio::test]
    async fn a_caller_that_was_removed_or_has_another_key_is_not_known() {
        let (host, me) = (Host::new(WORD), end("Laptop"));
        assert_eq!(meet(&host, &me, Wanted::Known(&host.saved())).await.0.err(), Some(Refusal::NotKnown));
        host.callers.lock().unwrap().push((me.device_id, host.saved().public_key));
        assert_eq!(meet(&host, &me, Wanted::Known(&host.saved())).await.0.err(), Some(Refusal::NotKnown));
    }

    #[tokio::test]
    async fn a_password_does_not_let_a_caller_take_a_known_ones_place() {
        let (host, me) = (Host::new(WORD), end("Laptop"));
        host.callers.lock().unwrap().push((me.device_id, host.saved().public_key));
        assert!(meet(&host, &me, Wanted::Password(WORD)).await.1.is_err());
    }

    #[tokio::test]
    async fn what_is_asked_for_is_cut_to_what_there_is() {
        let (host, me) = (Host::new(WORD), end("Laptop\u{202e}\n and more"));
        for (asked, given) in [(vec!["view", "root", "files", "files"], Some(vec!["view", "files"])), (vec!["control"], None)] {
            let asked: Vec<String> = asked.into_iter().map(String::from).collect();
            let (mut near, mut far) = channels().await;
            let me = me_of(&me);
            let caller = async move {
                let _ = prove_caller(&mut near, &me_of(&me), Wanted::Password(WORD), &asked).await;
            };
            let hosting = async {
                let result = prove_host(&mut far, &host, FROM).await;
                drop(far);
                result
            };
            let ((), far) = tokio::join!(caller, hosting);
            match given {
                Some(given) => {
                    let far = far.unwrap();
                    assert_eq!(far.capabilities, given);
                    assert_eq!(far.peer.name, "Laptop and more", "a name cannot bend a text it stands in");
                }
                None => assert!(far.is_err(), "a session that does not see is none"),
            }
        }
    }

    #[tokio::test]
    async fn garbage_never_panics_and_never_gets_in() {
        let host = Host::new(WORD);
        for round in 0..300u32 {
            let (mut near, mut far) = channels().await;
            let mut noise = [0u8; 300];
            getrandom::fill(&mut noise).unwrap();
            let length = usize::from(noise[0]);
            let caller = async move {
                let Ok(_) = near.message().await else { return };
                let _ = match round % 3 {
                    0 => near.send(&noise[1..=length]).await.map_err(|_| Refusal::Broken),
                    1 => near.say(&Message::Login1 { data: protocol::encode(&noise[1..97]) }).await,
                    _ => near.say(&Message::Login3 { data: protocol::encode(&noise[1..65]) }).await,
                };
            };
            let ((), result) = tokio::join!(caller, prove_host(&mut far, &host, FROM));
            assert!(result.is_err());
        }
    }
}
