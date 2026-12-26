//! What an installation remembers between runs: which server it belongs to, its device
//! key, the keys it has pinned for other devices, and the person's refresh token.
//!
//! Everything is a file in one folder that only the user may read. The key and the token
//! are secrets; an app may keep them in the system's key store instead (see `Secrets`).

use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use remvanta_protocol::DeviceKey;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::devkey::Hardware;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Identity {
    /// The server's address, without a trailing slash.
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub organization: String,
    /// The server's grant-signing key, pinned when the server was first set.
    #[serde(default)]
    pub signing_key: String,
    #[serde(default)]
    pub device_id: Option<Uuid>,
    #[serde(default)]
    pub device_name: String,
    /// The local switch for unattended access. Only a person at this computer turns it on.
    #[serde(default)]
    pub unattended: bool,
    /// The local switch for files, turned off by a person at this computer.
    #[serde(default)]
    pub no_files: bool,
}

/// A key this device has seen for another device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pin {
    pub public_key: String,
    pub name: String,
    /// True once a person compared the verification code.
    pub verified: bool,
    /// True once this device proved its key in a session that a person at this computer
    /// approved, with this computer as the host. A record only: unattended access asked for
    /// it before 0.3.0.
    #[serde(default)]
    pub hosted: bool,
}

pub struct Store {
    dir: PathBuf,
    /// Called after every step, so that a test sees the folder as a stop there leaves it.
    #[cfg(test)]
    pub(crate) after: Option<Box<dyn Fn() + Send + Sync>>,
    /// A file that cannot be removed, as when another program holds it open on Windows.
    #[cfg(test)]
    pub(crate) stuck: Option<&'static str>,
}

/// The two files a device key can be in.
const KEY_FILES: [&str; 2] = ["device.key", "device.hwkey"];

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Store {
            dir: dir.to_owned(),
            #[cfg(test)]
            after: None,
            #[cfg(test)]
            stuck: None,
        })
    }

    /// Removes what direct connections kept here. They are gone since 0.11, and their folder holds a
    /// password's record and a key of its own. The key goes first: without the folder nobody could name
    /// it any more. What does not work now is tried again at the next start. Never in a trial.
    pub(crate) fn drop_direct(&self, hardware: Option<&Hardware>) {
        let dir = self.dir.join("direct");
        if !dir.is_dir() {
            return;
        }
        let key_gone = match fs::read(dir.join("device.hwkey")) {
            Ok(handle) => handle.is_empty() || hardware.is_some_and(|store| store.0.delete(&handle)),
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        };
        if !key_gone {
            log!("the key of direct connections could not be removed; the next start tries again");
            return;
        }
        match fs::remove_dir_all(&dir) {
            Ok(()) => log!("direct connections are gone: what they kept on this computer is removed"),
            Err(error) => log!("what direct connections kept could not be removed; the next start tries again: {error}"),
        }
    }

    pub(crate) fn read(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.dir.join(name)).ok()
    }

    /// Writes a file so that it is never seen half-written and only the user can read it.
    pub(crate) fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let tmp = self.dir.join(format!(".{name}.tmp"));
        {
            let mut options = fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&tmp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        fs::rename(&tmp, self.dir.join(name))?;
        self.stepped();
        Ok(())
    }

    fn stepped(&self) {
        #[cfg(test)]
        if let Some(after) = &self.after {
            after();
        }
    }

    /// Removes a file. One that is already gone counts as removed; any other failure is told.
    fn remove(&self, name: &str) -> Result<()> {
        #[cfg(test)]
        if self.stuck == Some(name) {
            anyhow::bail!("{name} cannot be removed");
        }
        match fs::remove_file(self.dir.join(name)) {
            Ok(()) => {
                self.stepped();
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn identity(&self) -> Identity {
        self.read("identity.json").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// A request to be added to a server that is not answered yet, with the key it was made with.
    pub(crate) fn asking(&self) -> Option<crate::runtime::Kept> {
        serde_json::from_slice(&self.read("asking.json")?).ok()
    }

    pub(crate) fn save_asking(&self, kept: &crate::runtime::Kept) -> Result<()> {
        self.write("asking.json", &serde_json::to_vec_pretty(kept)?)
    }

    pub(crate) fn forget_asking(&self) -> Result<()> {
        self.remove("asking.json")
    }

    pub fn save_identity(&self, identity: &Identity) -> Result<()> {
        self.write("identity.json", &serde_json::to_vec_pretty(identity)?)
    }

    pub fn key(&self) -> Option<DeviceKey> {
        DeviceKey::from_bytes(&self.read("device.key")?).ok()
    }

    /// The new key is written before the other kind goes: a write that fails leaves the old key.
    pub fn save_key(&self, key: &DeviceKey) -> Result<()> {
        self.write("device.key", &key.to_bytes())?;
        self.remove("device.hwkey")
    }

    /// The handle of a key that lives in secure hardware (see `devkey`). Not a secret.
    pub fn hardware_key(&self) -> Option<Vec<u8>> {
        self.read("device.hwkey").filter(|h| !h.is_empty())
    }

    pub fn save_hardware_key(&self, handle: &[u8]) -> Result<()> {
        self.write("device.hwkey", handle)?;
        self.remove("device.key")
    }

    /// The key files as they are, for `put_key_files`.
    pub(crate) fn key_files(&self) -> [Option<Vec<u8>>; 2] {
        KEY_FILES.map(|name| self.read(name))
    }

    /// Puts the key files back as they were. What did not change is not touched.
    pub(crate) fn put_key_files(&self, before: &[Option<Vec<u8>>; 2]) -> Result<()> {
        let changed = || KEY_FILES.iter().zip(before).filter(|(name, bytes)| self.read(name) != **bytes);
        for (name, bytes) in changed() {
            if let Some(bytes) = bytes {
                self.write(name, bytes)?;
            }
        }
        changed().try_for_each(|(name, _)| self.remove(name))
    }

    pub fn pins(&self) -> HashMap<Uuid, Pin> {
        self.read("pins.json").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save_pins(&self, pins: &HashMap<Uuid, Pin>) -> Result<()> {
        self.write("pins.json", &serde_json::to_vec_pretty(pins)?)
    }

    pub(crate) fn forget_pins(&self) -> Result<()> {
        self.remove("pins.json")
    }

    pub fn refresh_token(&self) -> Option<String> {
        String::from_utf8(self.read("refresh.token")?).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
    }

    pub fn save_refresh_token(&self, token: Option<&str>) -> Result<()> {
        match token {
            Some(token) => self.write("refresh.token", token.as_bytes()),
            // If the file cannot be removed, an empty one in its place also signs out: an empty
            // file is read as "not signed in". Only when both fail is the sign-in still there.
            None => self.remove("refresh.token").or_else(|_| self.write("refresh.token", b"")),
        }
    }

    /// Forgets the enrollment: the key, the device id, the pins and the switch for unattended
    /// access (a yes given to one enrollment is not a yes to the next). A request to be added goes
    /// too, else its yes would bring this computer back. The server and the person's sign-in stay. Every step is tried; the first failure is told.
    pub fn forget_device(&self) -> Result<()> {
        let asking = self.forget_asking();
        let mut identity = self.identity();
        identity.device_id = None;
        identity.device_name.clear();
        identity.unattended = false;
        let saved = self.save_identity(&identity);
        let key = self.remove("device.key");
        let hardware = self.remove("device.hwkey");
        let pins = self.forget_pins();
        asking.and(saved).and(key).and(hardware).and(pins)
    }
}

/// Copies who this computer is from one state folder to another, for a new version that is
/// tried before it is installed. The person's sign-in stays behind: its token works once,
/// and the installed version would lose it.
pub fn copy_identity(from: &Path, to: &Path) -> Result<()> {
    let (from, to) = (Store::open(from)?, Store::open(to)?);
    for name in ["identity.json", "device.key", "device.hwkey", "pins.json"] {
        if let Some(bytes) = from.read(name) {
            to.write(name, &bytes)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::devkey::{KeyStore, tests::Fake};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("remvanta-store-{name}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn forgetting_the_device_turns_unattended_access_off() {
        let dir = scratch("forget");
        let store = Store::open(&dir).unwrap();
        let mut identity = store.identity();
        identity.device_id = Some(Uuid::new_v4());
        identity.device_name = "Office PC".into();
        identity.unattended = true;
        store.save_identity(&identity).unwrap();

        store.forget_device().unwrap();
        // As after a restart: read again from the folder.
        let after = Store::open(&dir).unwrap().identity();
        assert!(after.device_id.is_none());
        assert!(!after.unattended, "the switch must not outlive the enrollment");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_for_a_trial_leaves_the_sign_in_behind() {
        let (from, to) = (scratch("copy-from"), scratch("copy-to"));
        let store = Store::open(&from).unwrap();
        store.save_identity(&Identity { device_name: "Office PC".into(), ..Default::default() }).unwrap();
        store.save_hardware_key(b"handle").unwrap();
        store.save_refresh_token(Some("secret")).unwrap();
        fs::create_dir(from.join("direct")).unwrap();
        fs::write(from.join("direct/device.hwkey"), b"other").unwrap();
        copy_identity(&from, &to).unwrap();
        let copy = Store::open(&to).unwrap();
        assert_eq!(copy.identity().device_name, "Office PC");
        assert_eq!(copy.hardware_key().as_deref(), Some(&b"handle"[..]));
        assert!(!to.join("direct").exists(), "what is left of direct connections is not copied");
        assert!(copy.refresh_token().is_none());
        assert_eq!(store.refresh_token().as_deref(), Some("secret"));
        fs::remove_dir_all(&from).unwrap();
        fs::remove_dir_all(&to).unwrap();
    }

    /// A folder as direct connections left it, with this handle of a key.
    fn with_direct(name: &str, handle: Option<&[u8]>) -> (PathBuf, Store) {
        let dir = scratch(name);
        fs::create_dir(dir.join("direct")).unwrap();
        for file in ["book.json", "password.json", "recent.json"] {
            fs::write(dir.join("direct").join(file), b"{}").unwrap();
        }
        if let Some(handle) = handle {
            fs::write(dir.join("direct/device.hwkey"), handle).unwrap();
        }
        let store = Store::open(&dir).unwrap();
        (dir, store)
    }

    #[test]
    fn what_direct_connections_kept_goes_and_nothing_else() {
        let fake = Arc::new(Fake::default());
        let (own, other) = (fake.create().unwrap(), fake.create().unwrap());
        let (dir, store) = with_direct("direct", Some(&other));
        store.save_hardware_key(&own).unwrap();
        store.save_identity(&Identity { device_name: "Office PC".into(), ..Default::default() }).unwrap();

        store.drop_direct(Some(&Hardware(fake.clone())));
        assert!(!dir.join("direct").exists());
        assert!(fake.public_key(&other).is_none(), "its key is gone too");
        assert!(fake.public_key(&own).is_some(), "the key for the server stays");
        assert_eq!(store.hardware_key(), Some(own));
        assert_eq!(store.identity().device_name, "Office PC");
        // The next start finds nothing to do.
        store.drop_direct(Some(&Hardware(fake)));
        fs::remove_dir_all(&dir).unwrap();

        // A key in a file goes with the folder.
        let (dir, store) = with_direct("direct-file", None);
        fs::write(dir.join("direct/device.key"), b"key").unwrap();
        store.drop_direct(None);
        assert!(!dir.join("direct").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Sees whether the folder is still there when its key is removed.
    struct Watching(PathBuf, std::sync::atomic::AtomicBool);

    impl KeyStore for Watching {
        fn create(&self) -> Option<Vec<u8>> {
            None
        }
        fn public_key(&self, _handle: &[u8]) -> Option<Vec<u8>> {
            None
        }
        fn sign(&self, _handle: &[u8], _message: &[u8]) -> Option<Vec<u8>> {
            None
        }
        fn delete(&self, handle: &[u8]) -> bool {
            let there = handle == b"handle" && self.0.join("direct/device.hwkey").exists();
            self.1.store(there, std::sync::atomic::Ordering::Relaxed);
            true
        }
    }

    #[test]
    fn the_key_of_direct_connections_goes_before_the_folder_that_names_it() {
        let (dir, store) = with_direct("direct-order", Some(b"handle"));
        let watching = Arc::new(Watching(dir.clone(), Default::default()));
        store.drop_direct(Some(&Hardware(watching.clone())));
        assert!(watching.1.load(std::sync::atomic::Ordering::Relaxed));
        assert!(!dir.join("direct").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_key_that_may_still_be_there_keeps_the_folder_for_the_next_start() {
        let mut silent = Fake::default();
        silent.silent = true;
        let silent = Hardware(Arc::new(silent));
        // No answer, a trial's key store, and no key store at all.
        for hardware in [Some(silent.clone()), Some(Hardware(Arc::new(Fake::default())).read_only()), None] {
            let (dir, store) = with_direct("direct-silent", Some(&[0]));
            store.drop_direct(hardware.as_ref());
            assert!(dir.join("direct/device.hwkey").exists());
            assert!(dir.join("direct/book.json").exists());
            store.drop_direct(Some(&Hardware(Arc::new(Fake::default()))));
            assert!(!dir.join("direct").exists(), "the next start removes it");
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn a_key_that_cannot_be_written_leaves_the_one_of_the_other_kind() {
        let dir = scratch("kinds");
        let store = Store::open(&dir).unwrap();
        // Nothing can be written over a folder.
        let shut = |name: &str| fs::create_dir(dir.join(format!(".{name}.tmp"))).unwrap();
        store.save_hardware_key(b"handle").unwrap();
        shut("device.key");
        assert!(store.save_key(&DeviceKey::generate().unwrap()).is_err());
        assert_eq!(store.hardware_key().as_deref(), Some(&b"handle"[..]));
        fs::remove_dir(dir.join(".device.key.tmp")).unwrap();

        store.save_key(&DeviceKey::generate().unwrap()).unwrap();
        assert!(store.hardware_key().is_none());
        shut("device.hwkey");
        assert!(store.save_hardware_key(b"handle").is_err());
        assert!(store.key().is_some());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn signing_out_removes_the_token_and_a_missing_file_is_fine() {
        let dir = scratch("token");
        let store = Store::open(&dir).unwrap();
        store.save_refresh_token(Some("secret")).unwrap();
        assert_eq!(store.refresh_token().as_deref(), Some("secret"));
        store.save_refresh_token(None).unwrap();
        assert!(store.refresh_token().is_none());
        store.save_refresh_token(None).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn signing_out_says_so_when_the_token_cannot_be_removed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("readonly");
        let store = Store::open(&dir).unwrap();
        store.save_refresh_token(Some("secret")).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        // Root may write anywhere: nothing to check then.
        if fs::write(dir.join("probe"), b"x").is_ok() {
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
            fs::remove_dir_all(&dir).unwrap();
            return;
        }
        assert!(store.save_refresh_token(None).is_err(), "a token that is still there must not be reported as removed");
        assert_eq!(store.refresh_token().as_deref(), Some("secret"));
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }
}
