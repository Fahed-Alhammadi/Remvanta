//! What an installation remembers about direct connections, in a folder of its own.
use anyhow::Result;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::store::Store;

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
}

/// This computer's earlier key naming the one it has now (`contracts/direct.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Replaced {
    pub old_public_key: String,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Book {
    pub enabled: bool,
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
