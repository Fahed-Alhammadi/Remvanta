//! What an installation remembers about direct connections, in a folder of its own.
use std::collections::HashMap;

use anyhow::{Result, anyhow};
use remvanta_protocol as protocol;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::password::PasswordFile;
use crate::store::Store;

/// The file with the password's record.
pub const PASSWORD: &str = "password.json";
const BOOK: &str = "book.json";
const RECENT: &str = "recent.json";
const RECENT_KEPT: usize = 200;

/// A computer that may connect to this one without the password.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Caller {
    pub device_id: Uuid,
    pub public_key: String,
    pub name: String,
    pub platform: String,
    /// Unix seconds.
    pub last_used: u64,
    pub address: String,
}

/// A computer this one connects to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub device_id: Uuid,
    pub public_key: String,
    pub name: String,
    pub platform: String,
    pub address: String,
    /// What it said it runs, the last time.
    #[serde(default)]
    pub system: String,
    /// Which computer of a server it said it is, the last time.
    #[serde(default)]
    pub on_server: Option<ServerProof>,
}

/// A computer's word that it is a certain computer of a server (`contracts/direct.md`). Kept as it
/// was given: whether it is true is looked at against the server's list each time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerProof {
    /// The id that server gave it.
    pub device_id: Uuid,
    /// The hash of the connection it was said in.
    pub hash: String,
    pub signature: String,
}

impl Saved {
    /// The computer of the server that this one has proven to be. `keys`: what the server lists.
    pub fn on_server(&self, keys: &HashMap<Uuid, String>) -> Option<Uuid> {
        let proof = self.on_server.as_ref()?;
        let key = protocol::decode(keys.get(&proof.device_id)?).ok()?;
        let hash = protocol::decode(&proof.hash).ok()?;
        let message = protocol::direct::server_message(&hash, self.device_id, proof.device_id);
        protocol::verify_signature(&key, &message, &proof.signature).ok()?;
        Some(proof.device_id)
    }
}

/// This computer's earlier key naming the one it has now (`contracts/direct.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Replaced {
    pub old_public_key: String,
    pub signature: String,
}

/// For what was written before there was this choice.
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Book {
    pub enabled: bool,
    /// Others on the network may find this computer while the switch above is on.
    #[serde(default = "yes")]
    pub discoverable: bool,
    pub port: u16,
    /// This installation's id in direct connections. Not the one a server gave it.
    pub device_id: Uuid,
    pub callers: Vec<Caller>,
    pub saved: Vec<Saved>,
    pub replaced: Option<Replaced>,
}

impl Book {
    /// Reads the book, or begins one. One that cannot be read lets nobody in.
    pub fn open(store: &Store) -> Result<Book> {
        if let Some(bytes) = store.read(BOOK) {
            match serde_json::from_slice(&bytes) {
                Ok(book) => return Ok(book),
                Err(error) => log!("direct: the saved computers could not be read ({error}); starting with none"),
            }
        }
        let book = Book {
            enabled: false,
            discoverable: true,
            port: super::address::PORT,
            device_id: Uuid::new_v4(),
            callers: Vec::new(),
            saved: Vec::new(),
            replaced: None,
        };
        book.save(store)?;
        Ok(book)
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        store.write(BOOK, &serde_json::to_vec_pretty(self)?)
    }
}

/// Everything another program on the same computer needs to take over its direct
/// connections (the system service, from the app), so that no other computer notices.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandOver {
    pub device_id: Uuid,
    pub port: u16,
    pub enabled: bool,
    #[serde(default = "yes")]
    pub discoverable: bool,
    pub password: PasswordFile,
    pub callers: Vec<Caller>,
    pub old_public_key: String,
    /// The old key's word that `new` takes its place (`contracts/direct.md`).
    pub signature: String,
}

impl HandOver {
    /// Writes it into the folder of the program that takes over, whose key is `new`. Refused,
    /// and nothing changed, when the old key did not sign for that very key.
    pub fn take(self, store: &Store, new: &[u8]) -> Result<()> {
        let old = protocol::decode(&self.old_public_key)?;
        protocol::verify_signature(&old, &protocol::direct::replaced_message(self.device_id, new), &self.signature)
            .map_err(|_| anyhow!("the app's key did not agree to this"))?;
        let mut book = Book::open(store)?;
        book.device_id = self.device_id;
        book.port = self.port;
        book.enabled = self.enabled;
        book.discoverable = self.discoverable;
        book.callers.retain(|c| !self.callers.iter().any(|taken| taken.device_id == c.device_id));
        book.callers.extend(self.callers);
        book.replaced = Some(Replaced { old_public_key: self.old_public_key, signature: self.signature });
        store.write(PASSWORD, &serde_json::to_vec(&self.password)?)?;
        book.save(store)
    }
}

/// One connection, or one that was refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    /// Unix seconds.
    pub at: u64,
    pub name: String,
    pub address: String,
    pub seconds: u64,
    /// `connected`, or why it was refused.
    pub result: String,
}

impl Recent {
    /// Oldest first.
    pub fn all(store: &Store) -> Vec<Recent> {
        store.read(RECENT).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Never stops a connection: a list that cannot be written is only noted in the log.
    pub fn add(store: &Store, entry: Recent) {
        let mut all = Recent::all(store);
        all.push(entry);
        let extra = all.len().saturating_sub(RECENT_KEPT);
        all.drain(..extra);
        if let Err(error) = serde_json::to_vec(&all).map_err(Into::into).and_then(|bytes| store.write(RECENT, &bytes)) {
            log!("direct: the list of recent connections could not be written: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("remvanta-book-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn caller(name: &str) -> Caller {
        Caller {
            device_id: Uuid::new_v4(),
            public_key: "key".into(),
            name: name.into(),
            platform: "macos".into(),
            last_used: 5,
            address: "192.168.1.9".into(),
        }
    }

    #[test]
    fn a_new_book_is_off_and_has_an_id_that_stays() {
        let dir = scratch();
        let store = Store::open(&dir).unwrap().direct().unwrap();
        let book = Book::open(&store).unwrap();
        assert!(!book.enabled && book.callers.is_empty() && book.saved.is_empty());
        assert_eq!(book.port, super::super::address::PORT);
        assert_eq!(Book::open(&store).unwrap().device_id, book.device_id);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_was_written_is_read_again() {
        let dir = scratch();
        let store = Store::open(&dir).unwrap().direct().unwrap();
        let mut book = Book::open(&store).unwrap();
        book.enabled = true;
        book.port = 5000;
        book.callers.push(caller("Laptop"));
        book.save(&store).unwrap();
        let again = Book::open(&store).unwrap();
        assert_eq!((again.enabled, again.port, again.callers[0].name.as_str()), (true, 5000, "Laptop"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_book_from_before_there_was_the_choice_lets_itself_be_found() {
        let old = format!(r#"{{"enabled":true,"port":47820,"device_id":"{}","callers":[],"saved":[],"replaced":null}}"#, Uuid::new_v4());
        let book: Book = serde_json::from_str(&old).unwrap();
        assert!(book.enabled && book.discoverable);
    }

    #[test]
    fn leaving_a_server_does_not_touch_it() {
        let dir = scratch();
        let store = Store::open(&dir).unwrap();
        let direct = store.direct().unwrap();
        let mut book = Book::open(&direct).unwrap();
        book.callers.push(caller("Laptop"));
        book.save(&direct).unwrap();
        store.forget_device().unwrap();
        assert_eq!(Book::open(&direct).unwrap().callers.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_book_is_off_and_knows_nobody() {
        let dir = scratch();
        let store = Store::open(&dir).unwrap().direct().unwrap();
        std::fs::write(dir.join("direct").join("book.json"), b"{ \"enabled\": true, ").unwrap();
        let book = Book::open(&store).unwrap();
        assert!(!book.enabled && book.callers.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_take_over_needs_the_old_keys_word_for_this_very_key() {
        use remvanta_protocol::{DeviceKey, direct::replaced_message, encode};
        let dir = scratch();
        let store = Store::open(&dir).unwrap().direct().unwrap();
        let before = Book::open(&store).unwrap();
        let (old, new, stranger) = (DeviceKey::generate().unwrap(), DeviceKey::generate().unwrap(), DeviceKey::generate().unwrap());
        let id = Uuid::new_v4();
        let given = |signature: String| HandOver {
            device_id: id,
            port: 5000,
            enabled: true,
            discoverable: false,
            password: crate::direct::password::make("meadow-lamp-river").unwrap(),
            callers: vec![caller("Laptop")],
            old_public_key: encode(&old.public_key()),
            signature,
        };
        let message = replaced_message(id, &new.public_key());
        for wrong in [stranger.sign(&message), old.sign(&replaced_message(id, &stranger.public_key())), String::new()] {
            assert!(given(wrong).take(&store, &new.public_key()).is_err());
            let still = Book::open(&store).unwrap();
            assert_eq!((still.device_id, still.enabled, still.callers.len()), (before.device_id, false, 0));
            assert!(store.read(PASSWORD).is_none());
        }
        given(old.sign(&message)).take(&store, &new.public_key()).unwrap();
        let taken = Book::open(&store).unwrap();
        assert_eq!((taken.device_id, taken.enabled, taken.port, taken.callers[0].name.as_str()), (id, true, 5000, "Laptop"));
        assert!(!taken.discoverable, "what a person turned off stays off");
        assert_eq!(taken.replaced.unwrap().old_public_key, encode(&old.public_key()));
        assert!(!format!("{:?}", given(String::new())).contains("setup"), "the record cannot be printed");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_last_two_hundred_connections_are_kept() {
        let dir = scratch();
        let store = Store::open(&dir).unwrap().direct().unwrap();
        for at in 0..205 {
            Recent::add(
                &store,
                Recent { at, name: String::new(), address: "192.168.1.9".into(), seconds: 0, result: "wrong_password".into() },
            );
        }
        let kept = Recent::all(&store);
        assert_eq!((kept.len(), kept[0].at, kept[199].at), (200, 5, 204));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
