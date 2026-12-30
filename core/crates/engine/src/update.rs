//! The core's own updater (docs/adr/0010), used by the test agent. The desktop app uses
//! Tauri's updater with the same feed and key (docs/adr/0014).
//!
//! The work is done by `cargo-packager-updater`: it reads the feed, downloads the new
//! build, checks its signature and puts it in place. This file decides when that happens
//! and tells the app about it. Nothing here restarts the app.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use base64::Engine as _;
use cargo_packager_updater::{Config as Feed, Update, UpdaterBuilder, semver::Version, url::Url};
use sha2::{Digest, Sha256};

/// This system, as it stands in the tag of its releases (`v0.17.0-windows`) and in the name of its feed.
pub const SYSTEM: &str = if cfg!(windows) {
    "windows"
} else if cfg!(target_os = "macos") {
    "mac"
} else {
    "linux"
};
/// Each system is released alone and has a feed of its own, at a place that never changes (docs/adr/0026). The GitHub API
/// is never asked. Installed apps know this address: never move or rename it.
pub const FEED: &str = if cfg!(windows) {
    "https://github.com/Fahed-Alhammadi/Remvanta/releases/download/updates/windows.json"
} else if cfg!(target_os = "macos") {
    "https://github.com/Fahed-Alhammadi/Remvanta/releases/download/updates/mac.json"
} else {
    "https://github.com/Fahed-Alhammadi/Remvanta/releases/download/updates/linux.json"
};
/// Where a build that cannot replace itself sends the person.
pub const RELEASES: &str = "https://fahed-alhammadi.github.io/Remvanta/#get";
/// The public half of this project's update key: 32 bytes in base64.
pub const PUBLIC_KEY: &str = "mEBbNvaGH4Jr2472c0n/0zG6ub1AOT9OH/VGR9NOlKQ=";

/// Where updates come from and how they are checked.
#[derive(Clone, Debug)]
pub struct UpdateConfig {
    pub feed: String,
    /// 32 bytes in base64.
    pub public_key: String,
    /// The file to replace. Without it: the AppImage this app was started from on Linux,
    /// the running program on Windows.
    pub executable: Option<PathBuf>,
}

impl UpdateConfig {
    /// The released app's settings.
    pub fn released() -> Self {
        UpdateConfig { feed: FEED.into(), public_key: PUBLIC_KEY.into(), executable: None }
    }
}

/// What the app shows. `state` is one of:
/// `idle` (nothing looked for yet), `checking`, `current` (this is the newest version),
/// `downloading`, `ready` (downloaded and checked: offer "Restart to update"),
/// `installed` (in place: start the app again), `manual` (a newer version exists and this
/// build cannot replace itself: link to the release page), `failed`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub state: &'static str,
    pub version: String,
    pub notes: String,
    pub error: String,
}

type Tell = Arc<dyn Fn(Report) + Send + Sync>;

struct Slot {
    busy: bool,
    ready: Option<(Update, Vec<u8>)>,
    last: Report,
}

#[derive(Clone)]
pub struct Updater {
    config: UpdateConfig,
    version: String,
    state_dir: PathBuf,
    tell: Tell,
    slot: Arc<Mutex<Slot>>,
}

/// The key as the updater wants it: minisign's form, with a key id made from the key
/// itself, wrapped in base64 once more.
pub fn minisign_key(public_key: &str) -> Result<String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let raw = b64.decode(public_key.trim()).context("the update key is not base64")?;
    if raw.len() != 32 {
        return Err(anyhow!("the update key is {} bytes, not 32", raw.len()));
    }
    let id = &Sha256::digest(&raw)[..8];
    let mut packed = b"Ed".to_vec();
    packed.extend_from_slice(id);
    packed.extend_from_slice(&raw);
    let name: String = id.iter().rev().map(|b| format!("{b:02X}")).collect();
    Ok(b64.encode(format!("untrusted comment: minisign public key: {name}\n{}\n", b64.encode(packed))))
}

/// Automatic updates are on until the person turns them off. `setting` is `update.json`
/// in the app's state folder.
pub fn automatic(setting: &Path) -> bool {
    std::fs::read(setting)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|v| v["automatic"].as_bool())
        .unwrap_or(true)
}

/// Whether this build can put a new version in its own place.
fn replaceable(config: &UpdateConfig) -> bool {
    if let Some(path) = &config.executable {
        return path.is_file();
    }
    if cfg!(target_os = "linux") {
        // Set by the AppImage's own starter.
        return std::env::var_os("APPIMAGE").map(PathBuf::from).is_some_and(|p| p.is_file());
    }
    if cfg!(windows) {
        // The installer leaves its uninstaller next to the program.
        return std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .is_some_and(|d| d.join("uninstall.exe").is_file());
    }
    false
}

/// How long reading the feed may take. The library counts a whole answer, not the silence in it.
const LOOK: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });
/// How long the download may take: the largest package on a line of a megabit a second.
const DOWNLOAD: Duration = Duration::from_secs(20 * 60);

/// Looks for a version newer than `version` and downloads it. The download is refused when
/// its signature does not fit the key. For a program that puts the new version in place
/// itself (the Windows service). Gives the version and the file, or None when up to date
/// or when `wanted` says no to the offered version.
pub fn fetch(config: &UpdateConfig, version: &str, wanted: impl Fn(&str) -> bool) -> Result<Option<(String, Vec<u8>)>> {
    let feed = Feed {
        endpoints: vec![Url::parse(&config.feed).context("the update address")?],
        pubkey: minisign_key(&config.public_key)?,
        windows: None,
    };
    let current = Version::parse(version).context("this program's version")?;
    let Some(mut update) = UpdaterBuilder::new(current, feed).timeout(LOOK).build()?.check().context("read the update feed")? else {
        return Ok(None);
    };
    // Asked before the download: a version the caller will not take is not fetched.
    if !wanted(&update.version) {
        return Ok(None);
    }
    update.timeout = Some(DOWNLOAD);
    let bytes = update.download().context("download the update")?;
    Ok(Some((update.version.clone(), bytes)))
}

impl Updater {
    pub fn new(config: UpdateConfig, version: &str, state_dir: &Path, tell: impl Fn(Report) + Send + Sync + 'static) -> Self {
        Updater {
            config,
            version: version.to_owned(),
            state_dir: state_dir.to_owned(),
            tell: Arc::new(tell),
            slot: Arc::new(Mutex::new(Slot { busy: false, ready: None, last: Report { state: "idle", ..Report::default() } })),
        }
    }

    fn setting(&self) -> PathBuf {
        self.state_dir.join("update.json")
    }

    pub fn automatic(&self) -> bool {
        automatic(&self.setting())
    }

    pub fn set_automatic(&self, on: bool) -> Result<()> {
        std::fs::write(self.setting(), serde_json::json!({"automatic": on}).to_string()).context("save the update setting")
    }

    /// What was said last, for an app that opens its settings later.
    pub fn last(&self) -> Report {
        self.slot.lock().expect("update").last.clone()
    }

    fn say(&self, report: Report) {
        self.slot.lock().expect("update").last = report.clone();
        (self.tell)(report);
    }

    /// Looks for a newer version on another thread and, when there is one, downloads it
    /// and checks its signature. Does nothing while an earlier look is still running.
    pub fn check(&self) {
        {
            let mut slot = self.slot.lock().expect("update");
            if slot.busy {
                return;
            }
            if slot.ready.is_some() {
                let again = slot.last.clone();
                drop(slot);
                return (self.tell)(again);
            }
            slot.busy = true;
        }
        let this = self.clone();
        std::thread::spawn(move || {
            this.say(Report { state: "checking", ..Report::default() });
            let report = this.look().unwrap_or_else(|error| Report { state: "failed", error: format!("{error:#}"), ..Report::default() });
            this.slot.lock().expect("update").busy = false;
            this.say(report);
        });
    }

    fn look(&self) -> Result<Report> {
        let feed = Feed {
            endpoints: vec![Url::parse(&self.config.feed).context("the update address")?],
            pubkey: minisign_key(&self.config.public_key)?,
            windows: None,
        };
        let current = Version::parse(&self.version).context("this app's version")?;
        let mut builder = UpdaterBuilder::new(current, feed).timeout(LOOK);
        if let Some(path) = &self.config.executable {
            builder = builder.executable_path(path);
        }
        let Some(mut update) = builder.build()?.check().context("read the update feed")? else {
            return Ok(Report { state: "current", ..Report::default() });
        };
        let found = Report {
            state: "manual",
            version: update.version.clone(),
            notes: update.body.clone().unwrap_or_default(),
            ..Report::default()
        };
        if !replaceable(&self.config) {
            return Ok(found);
        }
        self.say(Report { state: "downloading", ..found.clone() });
        // The download is refused here when its signature does not fit the key.
        update.timeout = Some(DOWNLOAD);
        let bytes = update.download().context("download the update")?;
        self.slot.lock().expect("update").ready = Some((update, bytes));
        Ok(Report { state: "ready", ..found })
    }

    /// Puts the downloaded version in place. On Linux the app then starts itself again; on
    /// Windows the installer takes over and this program ends inside the call.
    pub fn install(&self) {
        let Some((update, bytes)) = self.slot.lock().expect("update").ready.take() else {
            return;
        };
        let mut report = Report { version: update.version.clone(), ..Report::default() };
        // The updater keeps the old file for a moment in a folder on the same disk, and
        // gives up when the person's cache folder is missing. A new account may have none.
        if cfg!(target_os = "linux") {
            let cache = std::env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")));
            if let Some(cache) = cache {
                let _ = std::fs::create_dir_all(cache);
            }
        }
        match update.install(bytes) {
            Ok(()) => report.state = "installed",
            Err(error) => {
                report.state = "failed";
                report.error = format!("install the update: {error}");
            }
        }
        self.say(report);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_system_has_a_feed_of_its_own() {
        assert!(FEED.starts_with("https://github.com/Fahed-Alhammadi/Remvanta/releases/download/updates/"));
        assert!(FEED.ends_with(&format!("/{SYSTEM}.json")), "{FEED}");
    }

    #[test]
    fn the_key_is_packed_the_way_minisign_reads_it() {
        let b64 = base64::engine::general_purpose::STANDARD;
        let packed = minisign_key(&b64.encode([7u8; 32])).expect("key");
        let text = String::from_utf8(b64.decode(packed).expect("outer")).expect("text");
        let mut lines = text.lines();
        assert!(lines.next().expect("comment").starts_with("untrusted comment: minisign public key: "));
        let key = b64.decode(lines.next().expect("key line")).expect("inner");
        assert_eq!(key.len(), 42);
        assert_eq!(&key[..2], b"Ed");
        assert_eq!(&key[10..], &[7u8; 32]);
        assert!(minisign_key("AAAA").is_err());
        // The app's own key has the right size.
        assert!(minisign_key(PUBLIC_KEY).is_ok());
    }

    #[test]
    fn a_download_over_a_slow_line_is_not_given_up() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = server.local_addr().expect("its number");
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.expect("a caller");
                let mut asked = [0u8; 4096];
                let length = stream.read(&mut asked).unwrap_or(0);
                let head = |length: usize| {
                    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")
                };
                if asked[..length].starts_with(b"GET /feed") {
                    let feed = format!(r#"{{"version":"9.0.0","url":"http://{address}/file","signature":"bm9uZQ==","format":"appimage"}}"#);
                    let _ = write!(stream, "{}{feed}", head(feed.len()));
                    continue;
                }
                // Longer than a look at the feed may take.
                let _ = write!(stream, "{}", head(6));
                for _ in 0..6 {
                    std::thread::sleep(LOOK / 3);
                    let _ = stream.write_all(b"x");
                }
            }
        });
        let config = UpdateConfig { feed: format!("http://{address}/feed"), public_key: PUBLIC_KEY.into(), executable: None };
        // All of it came, and only then it is refused: nobody signed it.
        let error = format!("{:#}", fetch(&config, "1.0.0", |_| true).expect_err("not signed")).to_lowercase();
        assert!(!error.contains("timed out") && !error.contains("decoding response"), "{error}");
        assert!(error.contains("sign") || error.contains("base64") || error.contains("minisign"), "{error}");
        assert!(fetch(&config, "1.0.0", |_| false).expect("not wanted").is_none());
    }
}
