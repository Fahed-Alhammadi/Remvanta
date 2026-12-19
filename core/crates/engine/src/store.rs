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
}

/// A key this device has seen for another device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pin {
    pub public_key: String,
    pub name: String,
    /// True once a person compared the verification code.
    pub verified: bool,
    /// True once this device proved its key in a session that a person at this computer
    /// approved, with this computer as the host. Unattended access asks for it.
    #[serde(default)]
    pub hosted: bool,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Store { dir: dir.to_owned() })
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.dir.join(name)).ok()
    }

    /// Writes a file so that it is never seen half-written and only the user can read it.
    fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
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
        Ok(())
    }

    fn remove(&self, name: &str) {
        let _ = fs::remove_file(self.dir.join(name));
    }

    pub fn identity(&self) -> Identity {
        self.read("identity.json").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save_identity(&self, identity: &Identity) -> Result<()> {
        self.write("identity.json", &serde_json::to_vec_pretty(identity)?)
    }

    pub fn key(&self) -> Option<DeviceKey> {
        DeviceKey::from_bytes(&self.read("device.key")?).ok()
    }

    pub fn save_key(&self, key: &DeviceKey) -> Result<()> {
        self.remove("device.hwkey");
        self.write("device.key", &key.to_bytes())
    }

    /// The handle of a key that lives in secure hardware (see `devkey`). Not a secret.
    pub fn hardware_key(&self) -> Option<Vec<u8>> {
        self.read("device.hwkey").filter(|h| !h.is_empty())
    }

    pub fn save_hardware_key(&self, handle: &[u8]) -> Result<()> {
        self.remove("device.key");
        self.write("device.hwkey", handle)
    }

    pub fn pins(&self) -> HashMap<Uuid, Pin> {
        self.read("pins.json").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save_pins(&self, pins: &HashMap<Uuid, Pin>) -> Result<()> {
        self.write("pins.json", &serde_json::to_vec_pretty(pins)?)
    }

    pub fn refresh_token(&self) -> Option<String> {
        String::from_utf8(self.read("refresh.token")?).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
    }

    pub fn save_refresh_token(&self, token: Option<&str>) -> Result<()> {
        match token {
            Some(token) => self.write("refresh.token", token.as_bytes()),
            None => {
                self.remove("refresh.token");
                Ok(())
            }
        }
    }

    /// Forgets the enrollment: the key, the device id and the pins. The server and the
    /// person's sign-in stay.
    pub fn forget_device(&self) -> Result<()> {
        self.remove("device.key");
        self.remove("device.hwkey");
        self.remove("pins.json");
        let mut identity = self.identity();
        identity.device_id = None;
        identity.device_name.clear();
        self.save_identity(&identity)
    }
}
