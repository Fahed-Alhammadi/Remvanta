//! This device's own key: who it is to the server and to other devices.
//!
//! Where the computer has secure hardware and the app can reach it (the Secure Enclave on a
//! Mac, the TPM on Windows), the key is made inside it and never leaves: this program can
//! ask for a signature, and nothing can copy the key. Everywhere else the key is a file
//! that only the user's account can read. Which of the two it is, is said to the server and
//! shown to people, never guessed.
//!
//! The hardware is the app's business: it hands the core a [`KeyStore`]. The core keeps only
//! a handle, which is useless on any other computer.

use std::{fmt, sync::Arc};

use anyhow::{Result, anyhow};
use remvanta_protocol::{self as protocol, DeviceKey};

use crate::store::Store;

/// A place that holds P-256 keys and signs with them without giving them out.
pub trait KeyStore: Send + Sync {
    /// Makes a key and returns a handle to it, or None when this computer cannot.
    fn create(&self) -> Option<Vec<u8>>;
    /// The 65-byte uncompressed public point of the key behind a handle.
    fn public_key(&self, handle: &[u8]) -> Option<Vec<u8>>;
    /// ECDSA over SHA-256 of the message, as 64 bytes: r then s.
    fn sign(&self, handle: &[u8], message: &[u8]) -> Option<Vec<u8>>;
    /// Removes the key. True: it is gone, or there is nothing to remove, as with a handle that is
    /// only a sealed copy. False: it may still be there.
    fn delete(&self, handle: &[u8]) -> bool;
}

/// The app's key store, as the engine's configuration carries it.
#[derive(Clone)]
pub struct Hardware(pub Arc<dyn KeyStore>);

impl fmt::Debug for Hardware {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Hardware")
    }
}

impl Hardware {
    /// The same keys, to sign with and nothing else: none is made and none is removed.
    pub fn read_only(&self) -> Hardware {
        Hardware(Arc::new(ReadOnly(self.0.clone())))
    }
}

struct ReadOnly(Arc<dyn KeyStore>);

impl KeyStore for ReadOnly {
    fn create(&self) -> Option<Vec<u8>> {
        None
    }

    fn public_key(&self, handle: &[u8]) -> Option<Vec<u8>> {
        self.0.public_key(handle)
    }

    fn sign(&self, handle: &[u8], message: &[u8]) -> Option<Vec<u8>> {
        self.0.sign(handle, message)
    }

    fn delete(&self, _handle: &[u8]) -> bool {
        false
    }
}

pub(crate) enum Key {
    Software(DeviceKey),
    Hardware { handle: Vec<u8>, public: Vec<u8>, store: Hardware },
}

impl Key {
    /// A new key, in hardware when there is any and it works, else in software.
    pub fn generate(hardware: Option<&Hardware>) -> Result<Key> {
        if let Some(store) = hardware
            && let Some(handle) = store.0.create()
        {
            // Used once before it is relied on: a key that cannot sign is of no use, and
            // finding that out after enrolling would leave a device that cannot sign in.
            let key = store.0.public_key(&handle).map(|public| Key::Hardware { handle: handle.clone(), public, store: store.clone() });
            if let Some(key) = key
                && protocol::parse_public_key(&key.public_key()).is_ok()
                && key.sign(b"remvanta key check").is_ok()
            {
                return Ok(key);
            }
            store.0.delete(&handle);
            log!("this computer's secure hardware did not give a usable key; using a key in a file");
        }
        Ok(Key::Software(DeviceKey::generate().map_err(|_| anyhow!("no random numbers"))?))
    }

    /// The key this installation enrolled with. A hardware key whose hardware is gone, or
    /// which another computer's files were copied from, is no key: the device enrolls again.
    pub fn load(files: &Store, hardware: Option<&Hardware>) -> Option<Key> {
        if let Some(handle) = files.hardware_key() {
            let store = hardware?;
            let public = store.0.public_key(&handle)?;
            return Some(Key::Hardware { handle, public, store: store.clone() });
        }
        files.key().map(Key::Software)
    }

    pub fn save(&self, files: &Store) -> Result<()> {
        match self {
            Key::Software(key) => files.save_key(key),
            Key::Hardware { handle, .. } => files.save_hardware_key(handle),
        }
    }

    /// The key as it is kept while a server has not said yes to it: the word for where it is, and the
    /// key itself or its handle.
    pub fn kept(&self) -> (String, String) {
        let bytes = match self {
            Key::Software(key) => protocol::encode(&key.to_bytes()),
            Key::Hardware { handle, .. } => protocol::encode(handle),
        };
        (self.protection().to_owned(), bytes)
    }

    pub fn from_kept(kept: &(String, String), hardware: Option<&Hardware>) -> Option<Key> {
        let bytes = protocol::decode(&kept.1).ok()?;
        if kept.0 == "software" {
            return DeviceKey::from_bytes(&bytes).ok().map(Key::Software);
        }
        let store = hardware?;
        let public = store.0.public_key(&bytes)?;
        Some(Key::Hardware { handle: bytes, public, store: store.clone() })
    }

    /// Removes the key from the hardware. The files are the store's to remove.
    pub fn destroy(&self) {
        if let Key::Hardware { handle, store, .. } = self {
            store.0.delete(handle);
        }
    }

    pub fn public_key(&self) -> Vec<u8> {
        match self {
            Key::Software(key) => key.public_key(),
            Key::Hardware { public, .. } => public.clone(),
        }
    }

    /// What the server is told and people are shown: `hardware` or `software`.
    pub fn protection(&self) -> &'static str {
        match self {
            Key::Software(_) => "software",
            Key::Hardware { .. } => "hardware",
        }
    }

    /// Signs SHA-256 of the message; r||s as base64url.
    pub fn sign(&self, message: &[u8]) -> Result<String> {
        match self {
            Key::Software(key) => Ok(key.sign(message)),
            Key::Hardware { handle, public, store } => {
                let signature = store.0.sign(handle, message).ok_or_else(|| anyhow!("the secure hardware did not sign"))?;
                if signature.len() != 64 {
                    return Err(anyhow!("the secure hardware gave a signature of {} bytes", signature.len()));
                }
                let signature = protocol::encode(&signature);
                // Checked here, so a broken store shows up on this computer and not as a
                // refusal somewhere else.
                protocol::verify_signature(public, message, &signature)
                    .map_err(|_| anyhow!("the secure hardware gave a signature that does not verify"))?;
                Ok(signature)
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::testfolder::TestFolder;

    /// Stands in for secure hardware: the keys live in this object and handles are numbers.
    #[derive(Default)]
    pub struct Fake {
        keys: Mutex<Vec<Option<DeviceKey>>>,
        pub broken: bool,
        /// It does not answer when a key is to be removed.
        pub silent: bool,
    }

    impl Fake {
        /// The hardware as it is now.
        pub fn copy(&self) -> Fake {
            let copy = |key: &Option<DeviceKey>| key.as_ref().map(|key| DeviceKey::from_bytes(&key.to_bytes()).unwrap());
            Fake { keys: Mutex::new(self.keys.lock().unwrap().iter().map(copy).collect()), broken: self.broken, silent: self.silent }
        }
    }

    impl KeyStore for Fake {
        fn create(&self) -> Option<Vec<u8>> {
            let mut keys = self.keys.lock().unwrap();
            keys.push(Some(DeviceKey::generate().ok()?));
            Some(vec![keys.len() as u8 - 1])
        }

        fn public_key(&self, handle: &[u8]) -> Option<Vec<u8>> {
            self.keys.lock().unwrap().get(*handle.first()? as usize)?.as_ref().map(|k| k.public_key())
        }

        fn sign(&self, handle: &[u8], message: &[u8]) -> Option<Vec<u8>> {
            let keys = self.keys.lock().unwrap();
            let key = keys.get(*handle.first()? as usize)?.as_ref()?;
            let message = if self.broken { b"something else".as_slice() } else { message };
            protocol::decode(&key.sign(message)).ok()
        }

        fn delete(&self, handle: &[u8]) -> bool {
            if self.silent {
                return false;
            }
            if let Some(slot) = handle.first().and_then(|i| self.keys.lock().unwrap().get_mut(*i as usize).map(|s| s.take())) {
                drop(slot);
            }
            true
        }
    }

    fn scratch(name: &str) -> (TestFolder, Store) {
        let folder = TestFolder::new(name);
        let files = Store::open(&folder.join("state")).unwrap();
        (folder, files)
    }

    #[test]
    fn a_hardware_key_signs_and_only_its_handle_is_kept() {
        let fake = Arc::new(Fake::default());
        let hardware = Hardware(fake.clone());
        let key = Key::generate(Some(&hardware)).unwrap();
        assert_eq!(key.protection(), "hardware");
        let signature = key.sign(b"hello").unwrap();
        protocol::verify_signature(&key.public_key(), b"hello", &signature).unwrap();

        let (_folder, files) = scratch("hardware");
        key.save(&files).unwrap();
        assert!(files.key().is_none(), "a hardware key must not leave a software key file");
        let again = Key::load(&files, Some(&hardware)).expect("loads with the hardware");
        assert_eq!(again.public_key(), key.public_key());
        // Without the hardware (the files were copied to another computer) there is no key.
        assert!(Key::load(&files, None).is_none());
        assert!(Key::load(&files, Some(&Hardware(Arc::new(Fake::default())))).is_none());
        // Forgetting removes it from the hardware too.
        key.destroy();
        assert!(Key::load(&files, Some(&hardware)).is_none());
    }

    #[test]
    fn without_hardware_or_with_broken_hardware_the_key_is_a_file_and_says_so() {
        let key = Key::generate(None).unwrap();
        assert_eq!(key.protection(), "software");
        let (_folder, files) = scratch("software");
        key.save(&files).unwrap();
        assert!(files.hardware_key().is_none());
        assert_eq!(Key::load(&files, None).unwrap().public_key(), key.public_key());

        // Hardware that signs wrongly is not used, and its key does not stay behind.
        let broken = Arc::new(Fake { broken: true, ..Default::default() });
        let key = Key::generate(Some(&Hardware(broken.clone()))).unwrap();
        assert_eq!(key.protection(), "software");
        assert!(broken.public_key(&[0]).is_none());
    }

    #[test]
    fn a_trial_cannot_remove_or_make_a_hardware_key() {
        let hardware = Hardware(Arc::new(Fake::default()));
        let (_folder, files) = scratch("trial");
        Key::generate(Some(&hardware)).unwrap().save(&files).unwrap();
        let trial = hardware.read_only();
        let key = Key::load(&files, Some(&trial)).expect("the trial signs with the computer's own key");
        assert!(key.sign(b"hello").is_ok());
        // What the core does when the server says that this device was removed.
        key.destroy();
        assert!(Key::load(&files, Some(&hardware)).is_some(), "the installed version still has its key");
        assert_eq!(Key::generate(Some(&trial)).unwrap().protection(), "software");
    }

    #[test]
    fn a_signature_that_does_not_verify_is_never_sent() {
        let fake = Arc::new(Fake::default());
        let handle = fake.create().unwrap();
        let public = fake.public_key(&handle).unwrap();
        let broken = Arc::new(Fake { broken: true, ..Default::default() });
        let other = broken.create().unwrap();
        let key = Key::Hardware { handle: other, public, store: Hardware(broken) };
        assert!(key.sign(b"hello").is_err());
    }
}
