//! File transfer over the `files` data channel, see `contracts/control.md`.
//!
//! The sender offers a file by name and size; nothing is sent until the receiver accepts.
//! A host accepts by itself, because the person there granted `files` for the session; a
//! controller accepts each file by hand. The receiver writes into one folder of its own
//! choosing, under a temporary name, and gives the file its real name only after the size
//! and the SHA-256 match. A name can never leave that folder or replace a file.

use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::disk::{self, Entry, Part, Person, Place};

/// The most one file may be.
pub const MAX_FILE: u64 = 1 << 30;
/// The most one session may carry in each direction.
pub const MAX_SESSION: u64 = 5 << 30;
/// How many files may be on their way in one direction at once.
pub const MAX_ACTIVE: usize = 2;
/// Files one side may receive in one session, whatever their size. Without it, a stream of
/// empty files would cost the sender nothing and fill the folder.
pub const MAX_FILES: u32 = 500;
/// Free space a received file must leave on the disk. A full disk breaks the whole computer.
pub const RESERVE: u64 = 256 << 20;
/// File bytes in one message.
pub const CHUNK: usize = 32 * 1024;
/// The sender waits while this much is still queued in the channel.
const HIGH_WATER: u64 = 1 << 20;
const TEMP_PREFIX: &str = ".remvanta-part-";

/// What carries the messages. The real one is a WebRTC data channel.
pub trait Wire: Send + Sync {
    fn send(&self, data: &[u8], binary: bool) -> bool;
    /// Bytes handed over but not yet sent.
    fn buffered(&self) -> u64;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Control {
    // Sender to receiver.
    Offer {
        id: u32,
        name: String,
        size: u64,
        /// The `fetch` this is the answer to.
        #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
        answers: Option<u32>,
        /// With `browse`: the folder it is for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<String>,
    },
    Done {
        id: u32,
        sha256: String,
    },
    Cancel {
        id: u32,
    },
    // Receiver to sender.
    Accept {
        id: u32,
    },
    Reject {
        id: u32,
        code: String,
    },
    Saved {
        id: u32,
    },
    Failed {
        id: u32,
        code: String,
    },
    // Browsing: the controller asks, the host answers.
    List {
        id: u32,
        path: String,
    },
    Listing {
        id: u32,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        places: Vec<Place>,
        entries: Vec<Entry>,
        cut: bool,
        last: bool,
    },
    Fetch {
        id: u32,
        path: String,
    },
    Refused {
        id: u32,
        code: String,
    },
}

/// One change of one transfer, for the app. Never carries file contents.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    /// `out-N` for a file this device sends, `in-N` for one it receives.
    pub id: String,
    pub direction: &'static str,
    pub name: String,
    pub size: u64,
    pub done: u64,
    /// `offered`, `active`, `done`, `failed` or `cancelled`.
    pub state: &'static str,
    pub error: String,
    /// Where a received file was saved.
    pub path: String,
}

/// News from the thread that reads a file and sends it.
#[derive(Debug)]
pub enum Progress {
    Sent {
        id: u32,
        bytes: u64,
    },
    Finished {
        id: u32,
        error: Option<&'static str>,
    },
    /// The look at a folder is over.
    Listed,
    /// A file that was asked for is open, or why not.
    Opened {
        asked: u32,
        file: Result<(File, String, u64), &'static str>,
    },
    /// The place for a file that comes is made.
    Made {
        id: u32,
        part: Result<(File, Part), &'static str>,
    },
    /// A file that came has its name.
    Kept {
        id: u32,
        path: Result<PathBuf, &'static str>,
    },
}

pub type Notify = Arc<dyn Fn(Progress) + Send + Sync>;

struct Writing {
    file: File,
    part: Part,
    hasher: Sha256,
    got: u64,
    seq: u32,
}

struct Incoming {
    name: String,
    size: u64,
    writing: Option<Writing>,
    shown: Instant,
    /// The folder the person at the controller chose.
    to: Option<PathBuf>,
    /// A thread makes its place, or gives it its name.
    waits: bool,
}

struct Outgoing {
    /// The file, or where it is while nobody needed it yet.
    source: Source,
    name: String,
    size: u64,
    sent: u64,
    started: bool,
    /// The sending thread is done and its last news was read. A file that was sent then
    /// waits for the other side's answer.
    sent_all: bool,
    /// The other side said it has the file before this side's own news that all of it went out.
    saved: bool,
    /// The app was told how it ended. It is only still here because its thread has not stopped.
    over: bool,
    cancel: Arc<AtomicBool>,
}

enum Source {
    Path(PathBuf),
    Open(File),
    Gone,
}

/// What a session with `browse` may do on top: the disk, as the person who is signed in.
pub struct Browse {
    pub person: Option<Person>,
}

pub struct Transfers {
    browse: Option<Browse>,
    /// Looks at the disk that are not over.
    looking: usize,
    /// Free bytes on the disk that holds a folder. Tests replace it.
    space: fn(&Path) -> Option<u64>,
    dir: PathBuf,
    auto_accept: bool,
    wire: Arc<dyn Wire>,
    notify: Notify,
    incoming: HashMap<u32, Incoming>,
    outgoing: HashMap<u32, Outgoing>,
    next: u32,
    received: u64,
    received_files: u32,
    sent: u64,
}

/// Marks a received file as coming from elsewhere, so macOS checks it before it is opened
/// the first time, as it does for a download. Best effort.
#[cfg(target_os = "macos")]
fn mark_downloaded(path: &Path) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let _ = std::process::Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", &format!("0081;{now:x};Remvanta;")])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(not(target_os = "macos"))]
fn mark_downloaded(_path: &Path) {}

/// A file name that is safe to create in the receiving folder on any system, or nothing.
pub fn safe_name(name: &str) -> Option<&str> {
    // Characters that are not drawn but change how a name reads, such as the one that turns
    // "exe.gpj" around so that a program looks like a picture.
    let hidden =
        |c: char| matches!(c, '\u{61C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let bad = |c: char| c.is_control() || hidden(c) || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered = |c: char| c.is_ascii_digit() || matches!(c, '\u{B9}' | '\u{B2}' | '\u{B3}');
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.chars().count() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(numbered));
    let ok = !name.is_empty()
        && name.len() <= 200
        && name != "."
        && name != ".."
        && !name.contains(bad)
        && !name.ends_with(['.', ' '])
        && !name.starts_with(' ')
        // A name that starts with a dot is hidden on macOS and Linux, and can be a settings file.
        && !name.starts_with('.')
        && !device;
    ok.then_some(name)
}

/// `name`, or `name (2)`, `name (3)`… with the ending kept: the first that does not exist.
fn free_path(dir: &Path, name: &str, attempt: u32) -> PathBuf {
    if attempt <= 1 {
        return dir.join(name);
    }
    match name.rsplit_once('.') {
        Some((stem, ending)) if !stem.is_empty() => dir.join(format!("{stem} ({attempt}).{ending}")),
        _ => dir.join(format!("{name} ({attempt})")),
    }
}

impl Transfers {
    /// `dir` is where received files go. `auto_accept` is true on a host.
    pub fn new(dir: PathBuf, auto_accept: bool, browse: Option<Browse>, wire: Arc<dyn Wire>, notify: Notify) -> Self {
        Transfers {
            browse,
            looking: 0,
            dir,
            auto_accept,
            wire,
            notify,
            space: |dir| fs4::available_space(dir).ok(),
            incoming: HashMap::new(),
            outgoing: HashMap::new(),
            next: 1,
            received: 0,
            received_files: 0,
            sent: 0,
        }
    }

    fn say(&self, message: &Control) -> bool {
        serde_json::to_string(message).is_ok_and(|json| self.wire.send(json.as_bytes(), false))
    }

    fn out_update(id: u32, o: &Outgoing, state: &'static str, error: &str) -> Update {
        let (name, error) = (o.name.clone(), error.to_owned());
        Update { id: format!("out-{id}"), direction: "sending", name, size: o.size, done: o.sent, state, error, path: String::new() }
    }

    fn in_update(id: u32, i: &Incoming, state: &'static str, error: &str, path: &str) -> Update {
        let done = i.writing.as_ref().map_or(0, |w| w.got);
        let (name, error, path) = (i.name.clone(), error.to_owned(), path.to_owned());
        Update { id: format!("in-{id}"), direction: "receiving", name, size: i.size, done, state, error, path }
    }

    // ------------------------------------------------------------ sending

    /// Offers a file to the other side. Nothing is read until it accepts.
    pub fn send_file(&mut self, path: &Path) -> Update {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
        let refuse = |error: &str, size: u64| Update {
            id: String::new(),
            direction: "sending",
            name: name.clone(),
            size,
            done: 0,
            state: "failed",
            error: error.to_owned(),
            path: String::new(),
        };
        let Ok(meta) = std::fs::metadata(path) else {
            return refuse("not_found", 0);
        };
        let size = meta.len();
        if !meta.is_file() {
            return refuse("not_a_file", size);
        }
        if safe_name(&name).is_none() {
            return refuse("bad_name", size);
        }
        if size > MAX_FILE {
            return refuse("too_large", size);
        }
        if self.sent + size > MAX_SESSION {
            return refuse("session_limit", size);
        }
        if self.outgoing.len() >= MAX_ACTIVE {
            return refuse("busy", size);
        }
        let id = self.next;
        // The channel opens a moment after the session connects.
        if !self.say(&Control::Offer { id, name: name.clone(), size, answers: None, to: None }) {
            return refuse("not_ready", size);
        }
        self.next += 1;
        self.sent += size;
        let outgoing = Outgoing {
            source: Source::Path(path.to_owned()),
            name: name.clone(),
            size,
            sent: 0,
            started: false,
            sent_all: false,
            saved: false,
            over: false,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let update = Self::out_update(id, &outgoing, "offered", "");
        self.outgoing.insert(id, outgoing);
        update
    }

    fn start_sending(&mut self, id: u32) -> Option<Update> {
        let o = self.outgoing.get_mut(&id).filter(|o| !o.started)?;
        o.started = true;
        let update = Self::out_update(id, o, "active", "");
        let (source, size, cancel) = (std::mem::replace(&mut o.source, Source::Gone), o.size, o.cancel.clone());
        let (wire, notify) = (self.wire.clone(), self.notify.clone());
        std::thread::spawn(move || {
            let error = pump(id, source, size, &*wire, &cancel, &notify).err();
            notify(Progress::Finished { id, error });
        });
        Some(update)
    }

    /// The end of a file this side sends, for the app: told once. Only a file whose thread
    /// still runs stays on the list, until that has stopped.
    fn end_sending(&mut self, id: u32, state: &'static str, error: &str) -> Option<Update> {
        let o = self.outgoing.get_mut(&id).filter(|o| !o.over)?;
        o.over = true;
        o.cancel.store(true, Ordering::SeqCst);
        let update = Self::out_update(id, o, state, error);
        if !o.started || o.sent_all {
            self.outgoing.remove(&id);
        }
        Some(update)
    }

    /// News from a sending thread.
    pub fn progress(&mut self, progress: Progress) -> Option<Update> {
        match progress {
            Progress::Sent { id, bytes } => {
                let o = self.outgoing.get_mut(&id)?;
                o.sent = bytes;
                (!o.over).then(|| Self::out_update(id, o, "active", ""))
            }
            // All of it went out: now the receiver checks it and answers `saved` or `failed`.
            Progress::Finished { id, error: None } => {
                let o = self.outgoing.get_mut(&id)?;
                o.sent_all = true;
                if o.over {
                    self.outgoing.remove(&id);
                    return None;
                }
                o.sent = o.size;
                if o.saved {
                    return self.end_sending(id, "done", "");
                }
                Some(Self::out_update(id, o, "active", ""))
            }
            Progress::Finished { id, error: Some(error) } => {
                let o = self.outgoing.remove(&id)?;
                if o.over {
                    return None;
                }
                self.say(&Control::Cancel { id });
                Some(Self::out_update(id, &o, "failed", error))
            }
            Progress::Listed => {
                self.looking = self.looking.saturating_sub(1);
                None
            }
            Progress::Opened { asked, file } => self.opened(asked, file),
            Progress::Made { id, part } => {
                // Dropping the part removes the file: nobody waits for it any more.
                let i = self.incoming.get_mut(&id).filter(|i| i.waits)?;
                i.waits = false;
                match part {
                    Ok((file, part)) => {
                        i.writing = Some(Writing { file, part, hasher: Sha256::new(), got: 0, seq: 0 });
                        self.say(&Control::Accept { id });
                        Some(Self::in_update(id, self.incoming.get(&id)?, "active", "", ""))
                    }
                    Err(code) => self.fail_incoming(id, code),
                }
            }
            Progress::Kept { id, path } => {
                self.incoming.get(&id).filter(|i| i.waits)?;
                match path {
                    Ok(path) => self.saved(id, &path),
                    Err(code) => self.fail_incoming(id, code),
                }
            }
        }
    }

    // ----------------------------------------------------------- browsing

    /// The person whose disk it is, when this session may look at it now.
    fn disk(&self) -> Result<Option<Person>, &'static str> {
        let person = &self.browse.as_ref().ok_or("not_allowed")?.person;
        if disk::here(person.as_ref()) { Ok(person.clone()) } else { Err("nobody") }
    }

    fn refuse(&self, id: u32, code: &str) {
        self.say(&Control::Refused { id, code: code.to_owned() });
    }

    fn list(&mut self, id: u32, path: String) {
        let start = path.is_empty();
        let target = if start { Ok(PathBuf::new()) } else { disk::local_path(&path) };
        let (person, target) = match (self.disk(), target) {
            (Ok(person), Ok(target)) if self.looking < MAX_ACTIVE => (person, target),
            (Err(code), _) | (_, Err(code)) => return self.refuse(id, code),
            _ => return self.refuse(id, "busy"),
        };
        self.looking += 1;
        let (wire, notify) = (self.wire.clone(), self.notify.clone());
        let work = move |home: &Path| {
            let folder = disk::list(if start { home } else { &target })?;
            Ok((folder, if start { disk::places(home) } else { Vec::new() }))
        };
        disk::as_person(person, work, move |found| {
            let tell = |message: &Control| serde_json::to_string(message).is_ok_and(|json| wire.send(json.as_bytes(), false));
            match found {
                Err(code) => drop(tell(&Control::Refused { id, code: code.to_owned() })),
                Ok((folder, mut places)) => {
                    let mut parts = folder.entries.chunks(disk::PER_MESSAGE).peekable();
                    loop {
                        let entries = parts.next().unwrap_or_default().to_vec();
                        let last = parts.peek().is_none();
                        let (path, parent) = (folder.path.clone(), folder.parent.clone());
                        let message =
                            Control::Listing { id, path, parent, places: std::mem::take(&mut places), entries, cut: folder.cut, last };
                        if !tell(&message) || last {
                            break;
                        }
                    }
                }
            }
            notify(Progress::Listed);
        });
    }

    fn fetch(&mut self, asked: u32, path: &str) {
        let (person, target) = match (self.disk(), disk::local_path(path)) {
            (Ok(person), Ok(target)) if self.looking < MAX_ACTIVE && self.outgoing.len() < MAX_ACTIVE => (person, target),
            (Err(code), _) | (_, Err(code)) => return self.refuse(asked, code),
            _ => return self.refuse(asked, "busy"),
        };
        self.looking += 1;
        let notify = self.notify.clone();
        disk::as_person(person, move |_| disk::open(&target), move |file| notify(Progress::Opened { asked, file }));
    }

    fn opened(&mut self, asked: u32, file: Result<(File, String, u64), &'static str>) -> Option<Update> {
        self.looking = self.looking.saturating_sub(1);
        let (file, name, size) = match file {
            Ok((_, _, size)) if size > MAX_FILE => return self.refused(asked, "too_large"),
            Ok((_, _, size)) if self.sent + size > MAX_SESSION => return self.refused(asked, "session_limit"),
            Ok(_) if self.outgoing.len() >= MAX_ACTIVE => return self.refused(asked, "busy"),
            Ok(file) => file,
            Err(code) => return self.refused(asked, code),
        };
        let id = self.next;
        if !self.say(&Control::Offer { id, name: name.clone(), size, answers: Some(asked), to: None }) {
            return None;
        }
        self.next += 1;
        self.sent += size;
        let outgoing = Outgoing {
            source: Source::Open(file),
            name,
            size,
            sent: 0,
            started: false,
            sent_all: false,
            saved: false,
            over: false,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let update = Self::out_update(id, &outgoing, "offered", "");
        self.outgoing.insert(id, outgoing);
        Some(update)
    }

    fn refused(&self, id: u32, code: &str) -> Option<Update> {
        self.refuse(id, code);
        None
    }

    // ---------------------------------------------------------- receiving

    fn open(&mut self, id: u32) -> Result<(), &'static str> {
        let i = self.incoming.get_mut(&id).ok_or("unknown")?;
        // The folder is this device's own choice. A link in its place could send files elsewhere.
        std::fs::create_dir_all(&self.dir).map_err(|_| "disk")?;
        if std::fs::symlink_metadata(&self.dir).map_err(|_| "disk")?.file_type().is_symlink() {
            return Err("disk");
        }
        let (file, part) = Part::make(&self.dir, TEMP_PREFIX, None).map_err(|_| "disk")?;
        i.writing = Some(Writing { file, part, hasher: Sha256::new(), got: 0, seq: 0 });
        Ok(())
    }

    fn drop_incoming(&mut self, id: u32) -> Option<Incoming> {
        let mut i = self.incoming.remove(&id)?;
        if let Some(w) = i.writing.take() {
            // The file first: Windows removes none that is open.
            drop(w.file);
            drop(w.part);
        }
        Some(i)
    }

    fn fail_incoming(&mut self, id: u32, code: &'static str) -> Option<Update> {
        let i = self.drop_incoming(id)?;
        self.say(&Control::Failed { id, code: code.to_owned() });
        Some(Self::in_update(id, &i, "failed", code, ""))
    }

    /// The app's answer to an offered file.
    pub fn accept(&mut self, id: &str) -> Option<Update> {
        let id: u32 = id.strip_prefix("in-")?.parse().ok()?;
        if self.incoming.get(&id)?.writing.is_some() || self.incoming.get(&id)?.waits {
            return None;
        }
        if let Some(to) = self.incoming.get(&id)?.to.clone() {
            return self.make_place(id, to);
        }
        // Room for this file, for what is still to come of the others, and a reserve. When
        // the system cannot say how much is free, the file is taken and a full disk shows
        // as `disk` while writing.
        let _ = std::fs::create_dir_all(&self.dir);
        let size = self.incoming.get(&id)?.size;
        let coming: u64 = self.incoming.values().filter_map(|i| i.writing.as_ref().map(|w| i.size.saturating_sub(w.got))).sum();
        if (self.space)(&self.dir).is_some_and(|free| free < size.saturating_add(coming).saturating_add(RESERVE)) {
            return self.fail_incoming(id, "no_space");
        }
        if self.open(id).is_err() {
            return self.fail_incoming(id, "disk");
        }
        self.say(&Control::Accept { id });
        Some(Self::in_update(id, self.incoming.get(&id)?, "active", "", ""))
    }

    /// The same for a folder that the person at the controller chose. The answer comes once the place is made.
    fn make_place(&mut self, id: u32, to: PathBuf) -> Option<Update> {
        let person = match self.disk() {
            Ok(person) => person,
            Err(code) => return self.fail_incoming(id, code),
        };
        let (space, notify, owner) = (self.space, self.notify.clone(), person.clone());
        let size = self.incoming.get(&id)?.size;
        self.incoming.get_mut(&id)?.waits = true;
        let work = move |_: &Path| {
            if space(&to).is_some_and(|free| free < size.saturating_add(RESERVE)) {
                return Err("no_space");
            }
            Part::make(&to, TEMP_PREFIX, owner)
        };
        disk::as_person(person, work, move |part| notify(Progress::Made { id, part }));
        None
    }

    /// Stops a transfer in either direction and removes what was received of it.
    pub fn cancel(&mut self, id: &str) -> Option<Update> {
        if let Some(id) = id.strip_prefix("in-").and_then(|n| n.parse::<u32>().ok()) {
            let i = self.drop_incoming(id)?;
            self.received = self.received.saturating_sub(i.size);
            self.say(&Control::Reject { id, code: "cancelled".into() });
            return Some(Self::in_update(id, &i, "cancelled", "", ""));
        }
        let id: u32 = id.strip_prefix("out-")?.parse().ok()?;
        let update = self.end_sending(id, "cancelled", "")?;
        self.say(&Control::Cancel { id });
        Some(update)
    }

    /// A text message from the other side.
    pub fn text(&mut self, data: &[u8]) -> Option<Update> {
        if data.len() > if self.browse.is_some() { 4 * disk::LONGEST_PATH } else { 2048 } {
            return None;
        }
        match serde_json::from_slice::<Control>(data).ok()? {
            Control::Offer { id, name, size, to, .. } => {
                if self.incoming.contains_key(&id) {
                    return None;
                }
                let to = match to.map(|to| self.disk().and_then(|_| disk::local_path(&to))).transpose() {
                    Ok(to) => to,
                    Err(code) => {
                        self.say(&Control::Reject { id, code: code.to_owned() });
                        return None;
                    }
                };
                let code = if safe_name(&name).is_none() {
                    "bad_name"
                } else if size > MAX_FILE {
                    "too_large"
                } else if self.received + size > MAX_SESSION || self.received_files >= MAX_FILES {
                    "session_limit"
                } else if self.incoming.len() >= MAX_ACTIVE {
                    "busy"
                } else {
                    ""
                };
                if !code.is_empty() {
                    self.say(&Control::Reject { id, code: code.to_owned() });
                    return None;
                }
                self.received += size;
                self.received_files += 1;
                self.incoming.insert(id, Incoming { name, size, writing: None, shown: Instant::now(), to, waits: false });
                if self.auto_accept {
                    self.accept(&format!("in-{id}"))
                } else {
                    Some(Self::in_update(id, self.incoming.get(&id)?, "offered", "", ""))
                }
            }
            Control::Done { id, sha256 } => {
                let i = self.incoming.get_mut(&id).filter(|i| !i.waits)?;
                let Some(mut w) = i.writing.take() else {
                    return self.fail_incoming(id, "bad_data");
                };
                let whole = w.got == i.size && w.file.flush().is_ok() && w.file.sync_all().is_ok();
                let matches = hex::encode(w.hasher.clone().finalize()) == sha256.to_ascii_lowercase();
                let name = i.name.clone();
                let (part, chosen) = (w.part, i.to.clone());
                drop(w.file);
                if !whole || !matches {
                    drop(part);
                    return self.fail_incoming(id, if whole { "checksum" } else { "bad_data" });
                }
                let folder = chosen.clone().unwrap_or_else(|| self.dir.clone());
                let keep = move || {
                    // Whoever may read the folder may read the file: it was written as its owner's alone.
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::{MetadataExt, PermissionsExt};
                        if let Ok(about) = std::fs::metadata(&folder) {
                            let _ = std::fs::set_permissions(part.path(), std::fs::Permissions::from_mode(0o600 | (about.mode() & 0o044)));
                        }
                    }
                    let path = part.keep(|attempt| free_path(&folder, &name, attempt))?;
                    mark_downloaded(&path);
                    Ok(path)
                };
                if chosen.is_none() {
                    return match keep() {
                        Ok(path) => self.saved(id, &path),
                        Err(code) => self.fail_incoming(id, code),
                    };
                }
                self.incoming.get_mut(&id)?.waits = true;
                let person = self.browse.as_ref().and_then(|browse| browse.person.clone());
                let notify = self.notify.clone();
                disk::as_person(person, move |_| keep(), move |path| notify(Progress::Kept { id, path }));
                None
            }
            Control::Cancel { id } => {
                let i = self.drop_incoming(id)?;
                self.received = self.received.saturating_sub(i.size);
                Some(Self::in_update(id, &i, "cancelled", "", ""))
            }
            Control::List { id, path } => {
                self.list(id, path);
                None
            }
            Control::Fetch { id, path } => {
                self.fetch(id, &path);
                None
            }
            // Answers to a browser. This side never asks.
            Control::Listing { .. } | Control::Refused { .. } => None,
            Control::Accept { id } => self.start_sending(id),
            Control::Reject { id, code } | Control::Failed { id, code } => {
                let known = ["bad_name", "too_large", "session_limit", "busy", "disk", "no_space", "checksum", "bad_data", "cancelled"];
                let code = known.into_iter().find(|k| *k == code).unwrap_or("refused");
                if code == "cancelled" { self.end_sending(id, "cancelled", "") } else { self.end_sending(id, "failed", code) }
            }
            Control::Saved { id } => {
                // It counts once all of the file went out, which the sending thread may still have to say.
                let o = self.outgoing.get_mut(&id).filter(|o| o.started)?;
                if o.sent_all {
                    return self.end_sending(id, "done", "");
                }
                o.saved = true;
                None
            }
        }
    }

    fn saved(&mut self, id: u32, path: &Path) -> Option<Update> {
        let i = self.incoming.remove(&id)?;
        self.say(&Control::Saved { id });
        let mut update = Self::in_update(id, &i, "done", "", &path.to_string_lossy());
        update.done = i.size;
        Some(update)
    }

    /// A binary message: transfer id, sequence number, then file bytes.
    pub fn binary(&mut self, data: &[u8]) -> Option<Update> {
        if data.len() < 8 || data.len() > 8 + CHUNK {
            return None;
        }
        let id = u32::from_be_bytes(data[0..4].try_into().ok()?);
        let seq = u32::from_be_bytes(data[4..8].try_into().ok()?);
        let bytes = &data[8..];
        let i = self.incoming.get_mut(&id)?;
        let Some(w) = i.writing.as_mut() else {
            return self.fail_incoming(id, "bad_data");
        };
        if seq != w.seq || w.got + bytes.len() as u64 > i.size {
            return self.fail_incoming(id, "bad_data");
        }
        if w.file.write_all(bytes).is_err() {
            return self.fail_incoming(id, "disk");
        }
        w.hasher.update(bytes);
        w.got += bytes.len() as u64;
        w.seq += 1;
        if i.shown.elapsed() < Duration::from_millis(250) {
            return None;
        }
        i.shown = Instant::now();
        Some(Self::in_update(id, i, "active", "", ""))
    }
}

impl Drop for Transfers {
    /// The session is over: stop sending, and remove every file that is not complete.
    fn drop(&mut self) {
        for o in self.outgoing.values() {
            o.cancel.store(true, Ordering::SeqCst);
        }
        let ids: Vec<u32> = self.incoming.keys().copied().collect();
        for id in ids {
            self.drop_incoming(id);
        }
    }
}

/// Reads the file and sends it in order, no faster than the channel takes it.
fn pump(id: u32, source: Source, size: u64, wire: &dyn Wire, cancel: &AtomicBool, notify: &Notify) -> Result<(), &'static str> {
    let mut file = match source {
        Source::Path(path) => File::open(path).map_err(|_| "not_found")?,
        Source::Open(file) => file,
        Source::Gone => return Err("not_found"),
    };
    let mut hasher = Sha256::new();
    let mut message = vec![0u8; 8 + CHUNK];
    message[0..4].copy_from_slice(&id.to_be_bytes());
    let (mut sent, mut seq, mut told) = (0u64, 0u32, Instant::now());
    while sent < size {
        let mut waited = Instant::now();
        let mut queued = wire.buffered();
        while queued > HIGH_WATER {
            if cancel.load(Ordering::SeqCst) {
                return Err("cancelled");
            }
            std::thread::sleep(Duration::from_millis(5));
            let now = wire.buffered();
            if now < queued {
                waited = Instant::now();
            } else if waited.elapsed() > Duration::from_secs(30) {
                return Err("stalled");
            }
            queued = now;
        }
        if cancel.load(Ordering::SeqCst) {
            return Err("cancelled");
        }
        let want = CHUNK.min((size - sent) as usize);
        // The file must still be what was offered: a shorter one is an error, a longer one is cut.
        file.read_exact(&mut message[8..8 + want]).map_err(|_| "changed")?;
        message[4..8].copy_from_slice(&seq.to_be_bytes());
        hasher.update(&message[8..8 + want]);
        if !wire.send(&message[..8 + want], true) {
            return Err("connection");
        }
        sent += want as u64;
        seq += 1;
        if told.elapsed() >= Duration::from_millis(250) {
            told = Instant::now();
            notify(Progress::Sent { id, bytes: sent });
        }
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("cancelled");
    }
    let done = serde_json::to_string(&Control::Done { id, sha256: hex::encode(hasher.finalize()) }).map_err(|_| "connection")?;
    if !wire.send(done.as_bytes(), false) {
        return Err("connection");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, mpsc};

    use super::*;

    /// Keeps what was sent, to hand to the other side by hand.
    #[derive(Default)]
    struct Queue(Mutex<Vec<(Vec<u8>, bool)>>);
    impl Wire for Queue {
        fn send(&self, data: &[u8], binary: bool) -> bool {
            self.0.lock().unwrap().push((data.to_vec(), binary));
            true
        }
        fn buffered(&self) -> u64 {
            0
        }
    }

    struct Side {
        transfers: Transfers,
        out: Arc<Queue>,
        news: mpsc::Receiver<Progress>,
        updates: Vec<Update>,
    }

    fn side(dir: &Path, auto_accept: bool) -> Side {
        let out = Arc::new(Queue::default());
        let (tx, news) = mpsc::channel();
        let tx = Mutex::new(tx);
        let notify: Notify = Arc::new(move |p| {
            let _ = tx.lock().unwrap().send(p);
        });
        Side { transfers: Transfers::new(dir.to_owned(), auto_accept, None, out.clone(), notify), out, news, updates: Vec::new() }
    }

    /// Passes messages both ways until nothing moves any more.
    fn settle(a: &mut Side, b: &mut Side) {
        let mut quiet = 0;
        while quiet < 20 {
            let mut moved = false;
            for turn in 0..2 {
                let (from, to) = if turn == 0 { (&mut *a, &mut *b) } else { (&mut *b, &mut *a) };
                while let Ok(p) = from.news.try_recv() {
                    moved = true;
                    from.updates.extend(from.transfers.progress(p));
                }
                let messages: Vec<_> = from.out.0.lock().unwrap().drain(..).collect();
                for (data, binary) in messages {
                    moved = true;
                    to.updates.extend(if binary { to.transfers.binary(&data) } else { to.transfers.text(&data) });
                }
            }
            quiet = if moved { 0 } else { quiet + 1 };
            if !moved {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("remvanta-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("from")).unwrap();
        dir
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn names() {
        for good in ["report.pdf", "a", "two words.tar.gz", "naïve.txt", "console.log", "comet.txt"] {
            assert_eq!(safe_name(good), Some(good), "{good}");
        }
        let long = "a".repeat(201);
        for bad in [
            "",
            ".",
            "..",
            "../x",
            "a/b",
            "a\\b",
            "C:x",
            "x\n",
            "nul",
            "COM1.txt",
            "x.",
            "x ",
            " x",
            ".remvanta-part-1",
            "a?b",
            ".env",
            "photo\u{202E}gpj.exe",
            "a\u{200B}b",
            "conin$",
            "COM\u{B9}",
            "aux .txt",
            &long,
        ] {
            assert_eq!(safe_name(bad), None, "{bad:?}");
        }
    }

    // A folder made for everyone to read (the service's, or a person's Downloads) gets
    // files they can read; a folder that is its owner's alone keeps them the owner's.
    #[cfg(unix)]
    #[test]
    fn a_received_file_can_be_read_by_whoever_may_read_its_folder() {
        use std::os::unix::fs::PermissionsExt;
        for (folder, file) in [(0o755, 0o644), (0o750, 0o640), (0o700, 0o600)] {
            let dir = scratch(&format!("rights-{folder:o}"));
            let source = dir.join("from/note.txt");
            std::fs::write(&source, b"hello").unwrap();
            std::fs::create_dir_all(dir.join("to")).unwrap();
            std::fs::set_permissions(dir.join("to"), std::fs::Permissions::from_mode(folder)).unwrap();
            let (mut sender, mut host) = (side(&dir.join("unused"), false), side(&dir.join("to"), true));
            sender.transfers.send_file(&source);
            settle(&mut sender, &mut host);
            let saved = host.updates.iter().find(|u| u.state == "done").expect("saved");
            assert_eq!(std::fs::metadata(&saved.path).unwrap().permissions().mode() & 0o777, file, "folder {folder:o}");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    // The other computer can be quicker than this one's own news that all of the file went out.
    #[test]
    fn an_answer_that_overtakes_the_end_of_sending_is_not_lost() {
        let dir = scratch("overtaken");
        let source = dir.join("from/note.txt");
        std::fs::write(&source, b"a note").unwrap();
        let (mut sender, mut host) = (side(&dir.join("unused"), false), side(&dir.join("to"), true));
        let pass = |from: &mut Side, to: &mut Side| -> Vec<Update> {
            let messages: Vec<_> = from.out.0.lock().unwrap().drain(..).collect();
            messages.iter().filter_map(|(data, binary)| if *binary { to.transfers.binary(data) } else { to.transfers.text(data) }).collect()
        };
        sender.transfers.send_file(&source);
        pass(&mut sender, &mut host);
        assert_eq!(pass(&mut host, &mut sender)[0].state, "active");
        let finished = sender.news.recv_timeout(Duration::from_secs(10)).expect("the sending thread ends");
        // The file is saved and that is said, while `finished` still waits to be read.
        assert!(pass(&mut sender, &mut host).iter().any(|u| u.state == "done"));
        assert!(pass(&mut host, &mut sender).is_empty(), "not all of it is known to be sent yet");
        let update = sender.transfers.progress(finished).expect("an update");
        assert_eq!((update.state, update.done), ("done", 6));
        assert!(sender.transfers.outgoing.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A sender whose file went out as a whole, with the news of that already read.
    fn all_sent(dir: &Path) -> (Side, String) {
        let source = dir.join("from/note.txt");
        std::fs::write(&source, b"a note").unwrap();
        let mut sender = side(&dir.join("unused"), false);
        let id = sender.transfers.send_file(&source).id;
        let accept = format!(r#"{{"t":"accept","id":{}}}"#, &id[4..]);
        assert_eq!(sender.transfers.text(accept.as_bytes()).unwrap().state, "active");
        let finished = sender.news.recv_timeout(Duration::from_secs(10)).expect("the sending thread ends");
        assert_eq!(sender.transfers.progress(finished).unwrap().state, "active");
        (sender, id)
    }

    // Two that stayed on the list made every later file "busy".
    #[test]
    fn a_file_that_ends_badly_after_it_was_sent_leaves_the_list() {
        let dir = scratch("late");
        for (answer, state, error) in [
            (Some(r#"{"t":"failed","id":1,"code":"checksum"}"#), "failed", "checksum"),
            (Some(r#"{"t":"reject","id":1,"code":"cancelled"}"#), "cancelled", ""),
            (None, "cancelled", ""), // Cancelled on this side while it waited for the answer.
        ] {
            let (mut sender, id) = all_sent(&dir);
            let update = match answer {
                Some(answer) => sender.transfers.text(answer.as_bytes()),
                None => sender.transfers.cancel(&id),
            };
            let update = update.expect("an update");
            assert_eq!((update.state, update.error.as_str()), (state, error));
            assert!(sender.transfers.outgoing.is_empty(), "{state} {error}");
            assert!(sender.transfers.text(br#"{"t":"saved","id":1}"#).is_none(), "it is over");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    // The thread's news can still be waiting to be read when the end of a file was told.
    #[test]
    fn nothing_is_said_about_a_file_after_its_end() {
        let dir = scratch("after-the-end");
        let source = dir.join("from/note.txt");
        std::fs::write(&source, b"a note").unwrap();
        for by_the_other_side in [true, false] {
            let mut sender = side(&dir.join("unused"), false);
            let id = sender.transfers.send_file(&source).id;
            sender.transfers.text(br#"{"t":"accept","id":1}"#).unwrap();
            let finished = sender.news.recv_timeout(Duration::from_secs(10)).expect("the sending thread ends");
            let end = if by_the_other_side {
                sender.transfers.text(br#"{"t":"failed","id":1,"code":"disk"}"#)
            } else {
                sender.transfers.cancel(&id)
            };
            assert_eq!(end.unwrap().state, if by_the_other_side { "failed" } else { "cancelled" });
            assert!(sender.transfers.progress(Progress::Sent { id: 1, bytes: 3 }).is_none());
            assert!(sender.transfers.text(br#"{"t":"accept","id":1}"#).is_none());
            assert!(sender.transfers.text(br#"{"t":"saved","id":1}"#).is_none());
            assert!(sender.transfers.text(br#"{"t":"failed","id":1,"code":"disk"}"#).is_none());
            assert!(sender.transfers.cancel(&id).is_none());
            assert!(sender.transfers.progress(finished).is_none());
            assert!(sender.transfers.outgoing.is_empty());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_arrives_whole_and_never_replaces_one() {
        let dir = scratch("whole");
        let source = dir.join("from/data.bin");
        let bytes: Vec<u8> = (0..200_000u32).map(|n| (n * 7 % 251) as u8).collect();
        std::fs::write(&source, &bytes).unwrap();
        let (mut sender, mut host) = (side(&dir.join("unused"), false), side(&dir.join("to"), true));
        for expected in ["data.bin", "data (2).bin"] {
            let offered = sender.transfers.send_file(&source);
            assert_eq!((offered.state, offered.id.starts_with("out-")), ("offered", true));
            settle(&mut sender, &mut host);
            let saved = host.updates.iter().find(|u| u.state == "done").expect("saved");
            assert_eq!(Path::new(&saved.path), dir.join("to").join(expected));
            assert_eq!(std::fs::read(&saved.path).unwrap(), bytes);
            assert!(sender.updates.iter().any(|u| u.state == "done" && u.done == 200_000));
            sender.updates.clear();
            host.updates.clear();
        }
        assert_eq!(leftovers(&dir.join("to")), ["data (2).bin", "data.bin"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn empty_files_cannot_be_sent_without_end() {
        let dir = scratch("count");
        // A controller that is asked first keeps every offer waiting, so two at once is the limit.
        let mut asked = side(&dir.join("to"), false);
        for id in 0..3u32 {
            asked.transfers.text(format!(r#"{{"t":"offer","id":{id},"name":"empty-{id}","size":0}}"#).as_bytes());
        }
        let replies = |s: &Side| s.out.0.lock().unwrap().iter().map(|(d, _)| String::from_utf8_lossy(d).into_owned()).collect::<Vec<_>>();
        assert!(replies(&asked).iter().any(|r| r.contains("busy")), "{:?}", replies(&asked));

        // Whatever the size, the number of files in one session is limited.
        let mut host = side(&dir.join("to2"), true);
        host.transfers.received_files = MAX_FILES;
        host.transfers.text(br#"{"t":"offer","id":9,"name":"one-more","size":0}"#);
        assert!(replies(&host).iter().any(|r| r.contains("session_limit")), "{:?}", replies(&host));
    }

    #[test]
    fn a_controller_is_asked_first_and_may_say_no() {
        let dir = scratch("ask");
        let source = dir.join("from/notes.txt");
        std::fs::write(&source, b"hello").unwrap();
        let (mut host, mut controller) = (side(&dir.join("unused"), true), side(&dir.join("to"), false));
        host.transfers.send_file(&source);
        settle(&mut host, &mut controller);
        let offer = controller.updates.pop().expect("offer");
        assert_eq!((offer.state, offer.name.as_str(), offer.size), ("offered", "notes.txt", 5));
        assert!(leftovers(&dir.join("to")).is_empty(), "nothing is written before the answer");
        controller.transfers.cancel(&offer.id).unwrap();
        settle(&mut host, &mut controller);
        assert!(host.updates.iter().any(|u| u.state == "cancelled"));
        assert!(leftovers(&dir.join("to")).is_empty());

        host.transfers.send_file(&source);
        settle(&mut host, &mut controller);
        let offer = controller.updates.pop().expect("offer");
        controller.transfers.accept(&offer.id).unwrap();
        settle(&mut host, &mut controller);
        assert_eq!(std::fs::read(dir.join("to/notes.txt")).unwrap(), b"hello");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_that_would_fill_the_disk_is_not_started() {
        let dir = scratch("space");
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::write(from.join("big.bin"), vec![7u8; 4096]).unwrap();
        let (mut a, mut b) = (side(&dir.join("unused"), false), side(&to, true));
        // Enough for the file, but not for the reserve as well.
        b.transfers.space = |_| Some(4096 + RESERVE - 1);
        a.updates.push(a.transfers.send_file(&from.join("big.bin")));
        settle(&mut a, &mut b);
        assert!(a.updates.iter().any(|u| u.state == "failed" && u.error == "no_space"), "{:?}", a.updates);
        assert!(leftovers(&to).is_empty(), "{:?}", leftovers(&to));
        // With room it arrives, and a system that cannot say how much is free does not stop it.
        b.transfers.space = |_| Some(4096 + RESERVE);
        a.updates.push(a.transfers.send_file(&from.join("big.bin")));
        settle(&mut a, &mut b);
        b.transfers.space = |_| None;
        a.updates.push(a.transfers.send_file(&from.join("big.bin")));
        settle(&mut a, &mut b);
        assert_eq!(leftovers(&to).len(), 2, "{:?}", leftovers(&to));
    }

    #[test]
    fn bad_offers_and_bad_data_leave_nothing_behind() {
        let dir = scratch("bad");
        let to = dir.join("to");
        let mut host = side(&to, true);
        let say = |host: &mut Side, json: &str| host.transfers.text(json.as_bytes());
        let answers =
            |host: &Side| -> Vec<String> { host.out.0.lock().unwrap().drain(..).map(|(d, _)| String::from_utf8(d).unwrap()).collect() };

        assert!(say(&mut host, r#"{"t":"offer","id":1,"name":"../escape","size":1}"#).is_none());
        assert!(say(&mut host, r#"{"t":"offer","id":2,"name":"big","size":1073741825}"#).is_none());
        let refused = answers(&host);
        assert!(refused[0].contains("bad_name") && refused[1].contains("too_large"), "{refused:?}");
        assert!(leftovers(&to).is_empty());

        // More bytes than offered.
        say(&mut host, r#"{"t":"offer","id":3,"name":"x","size":2}"#).unwrap();
        let mut chunk = vec![0, 0, 0, 3, 0, 0, 0, 0];
        chunk.extend(b"abc");
        assert_eq!(host.transfers.binary(&chunk).unwrap().error, "bad_data");
        // A sequence number out of order.
        say(&mut host, r#"{"t":"offer","id":4,"name":"x","size":2}"#).unwrap();
        assert_eq!(host.transfers.binary(&[0, 0, 0, 4, 0, 0, 0, 1, b'a']).unwrap().error, "bad_data");
        // The right bytes with the wrong checksum.
        say(&mut host, r#"{"t":"offer","id":5,"name":"x","size":1}"#).unwrap();
        assert!(host.transfers.binary(&[0, 0, 0, 5, 0, 0, 0, 0, b'a']).is_none());
        assert_eq!(say(&mut host, r#"{"t":"done","id":5,"sha256":"00"}"#).unwrap().error, "checksum");
        // Cancelled half way.
        say(&mut host, r#"{"t":"offer","id":6,"name":"x","size":2}"#).unwrap();
        host.transfers.binary(&[0, 0, 0, 6, 0, 0, 0, 0, b'a']);
        assert_eq!(say(&mut host, r#"{"t":"cancel","id":6}"#).unwrap().state, "cancelled");
        assert!(leftovers(&to).is_empty(), "{:?}", leftovers(&to));

        // Two at once is the most, and a session that ends removes what is unfinished.
        say(&mut host, r#"{"t":"offer","id":7,"name":"x","size":2}"#).unwrap();
        say(&mut host, r#"{"t":"offer","id":8,"name":"y","size":2}"#).unwrap();
        answers(&host);
        assert!(say(&mut host, r#"{"t":"offer","id":9,"name":"z","size":2}"#).is_none());
        assert!(answers(&host)[0].contains("busy"));
        assert_eq!(leftovers(&to).len(), 2);
        drop(host);
        assert!(leftovers(&to).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A host with `browse`, and what a page would send and get.
    fn browsed(dir: &Path) -> Side {
        let mut host = side(&dir.join("own"), true);
        host.transfers.browse = Some(Browse { person: None });
        host
    }

    /// Sends one message and gives what comes back once nothing moves any more.
    fn page(host: &mut Side, message: serde_json::Value) -> Vec<serde_json::Value> {
        host.updates.extend(host.transfers.text(message.to_string().as_bytes()));
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(5));
            while let Ok(news) = host.news.try_recv() {
                host.updates.extend(host.transfers.progress(news));
            }
        }
        let sent: Vec<_> = host.out.0.lock().unwrap().drain(..).collect();
        sent.into_iter().filter(|(_, binary)| !binary).map(|(data, _)| serde_json::from_slice(&data).unwrap()).collect()
    }

    #[test]
    fn a_page_looks_into_a_folder_and_gets_a_file() {
        let dir = scratch("browse");
        let from = dir.join("from");
        std::fs::write(from.join("a.txt"), b"hello").unwrap();
        for n in 0..disk::PER_MESSAGE {
            std::fs::write(from.join(format!("{n}.bin")), b"").unwrap();
        }
        let mut host = browsed(&dir);
        let said = page(&mut host, serde_json::json!({"t": "list", "id": 7, "path": from.to_str()}));
        assert_eq!(said.len(), 2, "more than one message holds");
        assert!(said.iter().all(|m| m["t"] == "listing" && m["id"] == 7));
        assert_eq!((said[0]["last"].as_bool(), said[1]["last"].as_bool()), (Some(false), Some(true)));
        let entries: usize = said.iter().map(|m| m["entries"].as_array().unwrap().len()).sum();
        assert_eq!(entries, disk::PER_MESSAGE + 1);

        let said = page(&mut host, serde_json::json!({"t": "fetch", "id": 8, "path": from.join("a.txt").to_str()}));
        assert_eq!(
            (&said[0]["t"], &said[0]["for"], &said[0]["name"], &said[0]["size"]),
            (&"offer".into(), &8.into(), &"a.txt".into(), &5.into())
        );
        let said = page(&mut host, serde_json::json!({"t": "accept", "id": said[0]["id"]}));
        assert_eq!(said[0]["t"], "done");

        for (path, code) in
            [("relative", "bad_path"), (from.join("gone").to_str().unwrap(), "not_found"), (from.to_str().unwrap(), "not_a_file")]
        {
            let said = page(&mut host, serde_json::json!({"t": "fetch", "id": 9, "path": path}));
            assert_eq!((&said[0]["t"], &said[0]["code"]), (&"refused".into(), &code.into()), "{path}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn without_the_right_to_browse_nothing_of_the_disk_is_said() {
        let dir = scratch("nobrowse");
        let mut host = side(&dir.join("own"), true);
        for message in
            [serde_json::json!({"t": "list", "id": 1, "path": ""}), serde_json::json!({"t": "fetch", "id": 1, "path": "/etc/hosts"})]
        {
            assert_eq!(page(&mut host, message)[0]["code"], "not_allowed");
        }
        let said = page(&mut host, serde_json::json!({"t": "offer", "id": 1, "name": "a", "size": 1, "to": dir.to_str()}));
        assert_eq!((&said[0]["t"], &said[0]["code"]), (&"reject".into(), &"not_allowed".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_goes_to_the_chosen_folder_and_leaves_nothing_when_it_is_stopped() {
        let dir = scratch("to");
        let to = dir.join("from");
        let mut host = browsed(&dir);
        let offer = |id: u32| serde_json::json!({"t": "offer", "id": id, "name": "a.txt", "size": 5, "to": to.to_str()});
        let chunk = |id: u32| [&id.to_be_bytes()[..], &0u32.to_be_bytes()[..], b"hello"].concat();
        for (id, name) in [(1, "a.txt"), (2, "a (2).txt")] {
            assert_eq!(page(&mut host, offer(id))[0]["t"], "accept");
            host.transfers.binary(&chunk(id));
            let done = serde_json::json!({"t": "done", "id": id, "sha256": hex::encode(Sha256::digest(b"hello"))});
            assert_eq!(page(&mut host, done)[0]["t"], "saved");
            assert_eq!(std::fs::read(to.join(name)).unwrap(), b"hello");
        }
        // Stopped before its place was made, and in the middle.
        host.transfers.text(offer(3).to_string().as_bytes());
        page(&mut host, serde_json::json!({"t": "cancel", "id": 3}));
        page(&mut host, offer(4));
        host.transfers.binary(&chunk(4));
        drop(host);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(leftovers(&to), ["a (2).txt", "a.txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
