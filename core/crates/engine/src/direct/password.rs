//! The password, proved without being sent (OPAQUE), and what the far computer keeps of it.
use anyhow::{Result, anyhow};
use opaque_ke::{
    CipherSuite, ClientLogin, ClientLoginFinishParameters, ClientRegistration, ClientRegistrationFinishParameters, CredentialFinalization,
    CredentialRequest, CredentialResponse, Identifiers, ServerLogin, ServerLoginParameters, ServerRegistration, ServerSetup,
    argon2::Argon2,
};
use rand_opaque::rngs::OsRng;
use remvanta_protocol as protocol;
use serde::{Deserialize, Serialize};

/// The fewest characters a password has.
pub const SHORTEST: usize = 10;
/// One record on each computer, so its name does not matter.
const WHO: &[u8] = b"direct";

struct Suite;

impl CipherSuite for Suite {
    type OprfCs = opaque_ke::Ristretto255;
    type KeyExchange = opaque_ke::TripleDh<opaque_ke::Ristretto255, sha2_opaque::Sha512>;
    type Ksf = Argon2<'static>;
}

/// How hard a guess is for someone who stole the record: 64 MiB, three rounds.
fn stretch() -> Argon2<'static> {
    use opaque_ke::argon2::{Algorithm, Params, Version};
    Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(64 * 1024, 3, 1, None).expect("fixed numbers"))
}

/// What the far computer keeps. The password cannot be read from it, only guessed.
/// It cannot be printed, so that it does not end up in a log.
#[derive(Clone, Serialize, Deserialize)]
pub struct PasswordFile {
    setup: String,
    record: String,
}

/// Why a password is refused, or nothing. The page says the same (`direct-logic.ts`).
fn weak(password: &str) -> Option<&'static str> {
    let lower = password.to_lowercase();
    let different: std::collections::HashSet<char> = lower.chars().collect();
    let tried_first = ["password", "qwerty", "azerty", "remvanta", "abcdefgh"];
    let rest = tried_first.iter().fold(lower.clone(), |text, word| text.replace(word, ""));
    if password.chars().count() < SHORTEST {
        Some("a password needs 10 characters or more")
    } else if password.chars().all(|c| c.is_ascii_digit()) {
        Some("use letters as well as numbers")
    } else if different.len() < 5 || rest.chars().count() < 5 {
        Some("this password is easy to guess")
    } else {
        None
    }
}

impl std::fmt::Debug for PasswordFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

/// Makes what is kept for a new password. Takes a moment on purpose.
pub fn make(password: &str) -> Result<PasswordFile> {
    if let Some(why) = weak(password) {
        return Err(anyhow!(why));
    }
    let failed = |_| anyhow!("the password could not be set");
    let mut rng = OsRng;
    let setup = ServerSetup::<Suite>::new(&mut rng);
    let start = ClientRegistration::<Suite>::start(&mut rng, password.as_bytes()).map_err(failed)?;
    let answer = ServerRegistration::<Suite>::start(&setup, start.message, WHO).map_err(failed)?;
    let hard = stretch();
    let params = ClientRegistrationFinishParameters::new(Identifiers::default(), Some(&hard));
    let done = start.state.finish(&mut rng, password.as_bytes(), answer.message, params).map_err(failed)?;
    let record = ServerRegistration::<Suite>::finish(done.message);
    Ok(PasswordFile { setup: protocol::encode(&setup.serialize()), record: protocol::encode(&record.serialize()) })
}

/// The near computer's side of one attempt.
pub struct CallerLogin(ClientLogin<Suite>);

impl CallerLogin {
    pub fn start(password: &str) -> Result<(Self, Vec<u8>)> {
        let start = ClientLogin::<Suite>::start(&mut OsRng, password.as_bytes()).map_err(|_| anyhow!("no login"))?;
        Ok((CallerLogin(start.state), start.message.serialize().to_vec()))
    }

    /// Fails when the password is wrong, and just the same when the other end does not hold its
    /// record or stands in another channel.
    pub fn finish(self, password: &str, answer: &[u8], channel: &[u8]) -> Result<Vec<u8>> {
        let answer = CredentialResponse::<Suite>::deserialize(answer).map_err(|_| anyhow!("not a login"))?;
        let hard = stretch();
        let params = ClientLoginFinishParameters::new(Some(channel), Identifiers::default(), Some(&hard));
        let done = self.0.finish(&mut OsRng, password.as_bytes(), answer, params).map_err(|_| anyhow!("wrong password"))?;
        Ok(done.message.serialize().to_vec())
    }
}

/// The far computer's side of one attempt.
pub struct HostLogin(ServerLogin<Suite>);

fn context(channel: &[u8]) -> ServerLoginParameters<'_, '_> {
    ServerLoginParameters { context: Some(channel), identifiers: Identifiers::default() }
}

impl HostLogin {
    pub fn start(file: &PasswordFile, first: &[u8], channel: &[u8]) -> Result<(Self, Vec<u8>)> {
        let damaged = |_| anyhow!("the stored password is damaged");
        let setup = ServerSetup::<Suite>::deserialize(&protocol::decode(&file.setup)?).map_err(damaged)?;
        let record = ServerRegistration::<Suite>::deserialize(&protocol::decode(&file.record)?).map_err(damaged)?;
        let first = CredentialRequest::<Suite>::deserialize(first).map_err(|_| anyhow!("not a login"))?;
        let start = ServerLogin::<Suite>::start(&mut OsRng, &setup, Some(record), first, WHO, context(channel))
            .map_err(|_| anyhow!("not a login"))?;
        Ok((HostLogin(start.state), start.message.serialize().to_vec()))
    }

    pub fn finish(self, last: &[u8], channel: &[u8]) -> Result<()> {
        let last = CredentialFinalization::<Suite>::deserialize(last).map_err(|_| anyhow!("not a login"))?;
        self.0.finish(last, context(channel)).map(drop).map_err(|_| anyhow!("wrong password"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORD: &str = "correct horse battery";

    fn login(file: &PasswordFile, typed: &str, caller_hash: &[u8], host_hash: &[u8]) -> (bool, bool) {
        let (caller, first) = CallerLogin::start(typed).unwrap();
        let (host, second) = HostLogin::start(file, &first, host_hash).unwrap();
        match caller.finish(typed, &second, caller_hash) {
            Ok(third) => (true, host.finish(&third, host_hash).is_ok()),
            Err(_) => (false, false),
        }
    }

    #[test]
    fn the_right_password_is_proved_and_a_wrong_one_is_not() {
        let file = make(WORD).unwrap();
        assert_eq!(login(&file, WORD, b"one", b"one"), (true, true));
        assert_eq!(login(&file, "correct horse batterz", b"one", b"one"), (false, false));
    }

    #[test]
    fn a_proof_made_in_another_connection_does_not_count() {
        assert_eq!(login(&make(WORD).unwrap(), WORD, b"one", b"two"), (false, false));
    }

    #[test]
    fn a_last_message_that_was_made_up_is_refused() {
        let file = make(WORD).unwrap();
        let (_, first) = CallerLogin::start(WORD).unwrap();
        let (host, _) = HostLogin::start(&file, &first, b"one").unwrap();
        assert!(host.finish(&[7; 64], b"one").is_err());
        assert!(HostLogin::start(&file, b"nonsense", b"one").is_err());
    }

    #[test]
    fn ten_characters_are_needed() {
        assert!(make("123456789").is_err());
        assert!(make("äbcdéfghij").is_ok());
        assert!(make("äääääbéé").is_err(), "characters are counted, not bytes");
    }

    #[test]
    fn a_password_that_is_tried_first_is_refused() {
        for weak in ["1234567890", "202612222026", "aaaaaaaaaaaa", "abababababab", "Password123", "qwertyuiop", "remvanta123"] {
            assert!(make(weak).is_err(), "{weak}");
        }
        assert!(make("k7mw-p2xq-9rtd-hv4n").is_ok());
    }

    #[test]
    fn what_is_kept_can_be_stored_and_does_not_hold_the_password() {
        let text = serde_json::to_string(&make(WORD).unwrap()).unwrap();
        assert!(!text.contains("horse"));
        let again: PasswordFile = serde_json::from_str(&text).unwrap();
        assert_eq!(login(&again, WORD, b"one", b"one"), (true, true));
        assert_ne!(text, serde_json::to_string(&make(WORD).unwrap()).unwrap(), "two computers with one password keep different things");
    }
}
