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
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::disk::{self, Entry, Part, Place};

/// The most one file may be.
pub const MAX_FILE: u64 = 1 << 30;
/// The most one session may carry in each direction.
pub const MAX_SESSION: u64 = 5 << 30;
/// How many files may be on their way in one direction at once.
pub const MAX_ACTIVE: usize = 2;
/// Files one side may receive in one session, whatever their size. Without it, a stream of
/// empty files would cost the sender nothing and fill the folder.
pub const MAX_FILES: u32 = 500;
/// The same with `browse`, where whole folders are sent. Each folder counts as well.
pub const MAX_BROWSED: u32 = 10_000;
/// The least time between two files with `browse` that are complete. The server is told of each one, and takes no
/// more than about this many from a computer.
const APART: Duration = Duration::from_millis(28);
/// Free space a received file must leave on the disk. A full disk breaks the whole computer.
pub const RESERVE: u64 = 256 << 20;
/// File bytes in one message.
pub const CHUNK: usize = 32 * 1024;
/// The sender waits while this much is still queued in the channel.
const HIGH_WATER: u64 = 1 << 20;
const TEMP_PREFIX: &str = ".remvanta-part-";
/// Looks into folders at once, and how long one may take before the page is told.
const MAX_LOOKS: usize = 3;
const LOOK_AT_MOST: Duration = Duration::from_secs(20);

/// What carries the messages: a WebRTC data channel, or the session's tunnel.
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
        /// With the first answer: this computer knows `make`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        makes: bool,
    },
    Fetch {
        id: u32,
        path: String,
    },
    /// Make a folder of this name in that folder.
    Make {
        id: u32,
        path: String,
        name: String,
    },
    /// It is there, and this is its path: the name can have got a number.
    Made {
        id: u32,
        path: String,
    },
    Refused {
        id: u32,
        code: String,
    },
    /// So much of a file for a chosen folder is on the disk.
    Got {
        id: u32,
        bytes: u64,
    },
    /// Every file is off and no question is answered any more: the screen was locked, or the worker ended.
    Gone {
        code: String,
    },
}

/// What a page that asks is told when nothing can be done for it now: at the lock screen, or without a worker.
/// None for a message that needs no answer.
pub fn no_answer(data: &[u8], code: &str) -> Option<String> {
    let code = code.to_owned();
    let answer = match serde_json::from_slice::<Control>(data).ok()? {
        Control::List { id, .. } | Control::Fetch { id, .. } | Control::Make { id, .. } => Control::Refused { id, code },
        Control::Offer { id, .. } => Control::Reject { id, code },
        _ => return None,
    };
    serde_json::to_string(&answer).ok()
}

pub fn gone(code: &str) -> String {
    serde_json::to_string(&Control::Gone { code: code.to_owned() }).unwrap_or_default()
}

/// What a session has passed already. It is kept with the session, because one worker after the other can
/// do the work: each begins from it. It only ever grows, and it counts what passes, not what a worker says.
#[derive(Default)]
pub struct Counts {
    received: AtomicU64,
    /// Files that were offered to this side and folders that were asked for, taken or not.
    files: AtomicU64,
    sent: AtomicU64,
}

impl Counts {
    /// A message on its way to the worker.
    pub fn comes(&self, data: &[u8], binary: bool) {
        if binary {
            self.received.fetch_add(data.len().saturating_sub(8) as u64, Ordering::SeqCst);
        } else if matches!(serde_json::from_slice::<Control>(data), Ok(Control::Offer { .. } | Control::Make { .. })) {
            self.files.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A message on its way to the other computer.
    pub fn goes(&self, data: &[u8], binary: bool) {
        if binary {
            self.sent.fetch_add(data.len().saturating_sub(8) as u64, Ordering::SeqCst);
        }
    }

    /// For a new worker: three numbers of 8 bytes, big-endian.
    pub fn now(&self) -> Vec<u8> {
        [&self.received, &self.files, &self.sent].iter().flat_map(|count| count.load(Ordering::SeqCst).to_be_bytes()).collect()
    }

    #[cfg(test)]
    pub fn all(&self) -> (u64, u64, u64) {
        (self.received.load(Ordering::SeqCst), self.files.load(Ordering::SeqCst), self.sent.load(Ordering::SeqCst))
    }

    #[cfg(test)]
    pub fn raise(&self, received: u64, files: u64, sent: u64) {
        self.received.fetch_add(received, Ordering::SeqCst);
        self.files.fetch_add(files, Ordering::SeqCst);
        self.sent.fetch_add(sent, Ordering::SeqCst);
    }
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
    Sent { id: u32, bytes: u64 },
    Finished { id: u32, error: Option<&'static str> },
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
    /// How much of it the sender was told about: it sends no more than a little ahead of that.
    told: u64,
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

/// The sender of a file for a chosen folder hears of every this many bytes that they are on the disk.
const TOLD_EVERY: u64 = 1 << 20;

pub struct Transfers {
    /// The session may look at the whole disk. Only in the worker, which runs as the person whose disk it is.
    browse: bool,
    /// Looks into folders that are not over: since when, and whether they were answered.
    looks: Vec<(u32, Instant, Arc<AtomicBool>)>,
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
    /// When the last file with `browse` was complete.
    completed: Option<Instant>,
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
    pub fn new(dir: PathBuf, auto_accept: bool, browse: bool, wire: Arc<dyn Wire>, notify: Notify) -> Self {
        Transfers {
            browse,
            looks: Vec::new(),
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
            completed: None,
            sent: 0,
        }
    }

    /// The channel is cut, but the session goes on: every file that is under way fails. What was sent
    /// and received so far still counts towards the session's limits.
    pub fn cut(&mut self) -> Vec<Update> {
        let (going, coming): (Vec<u32>, Vec<u32>) = (self.outgoing.keys().copied().collect(), self.incoming.keys().copied().collect());
        let mut updates: Vec<Update> = going.into_iter().filter_map(|id| self.end_sending(id, "failed", "connection")).collect();
        for id in coming {
            // The file is closed and what came of it removed before the app hears of it.
            let done = self.incoming.get(&id).and_then(|i| i.writing.as_ref()).map_or(0, |w| w.got);
            if let Some(i) = self.drop_incoming(id) {
                updates.push(Update { done, ..Self::in_update(id, &i, "failed", "connection", "") });
            }
        }
        updates
    }

    /// A worker begins with what the session has passed before it (`Counts::now`).
    pub fn begin_from(&mut self, counts: &[u8]) {
        let [received, files, sent] = std::array::from_fn(|at| {
            counts.get(at * 8..at * 8 + 8).and_then(|bytes| bytes.try_into().ok()).map_or(u64::MAX, u64::from_be_bytes)
        });
        // Far below what could overflow with a file on top, and far above every limit.
        self.received = self.received.max(received.min(1 << 60));
        self.received_files = self.received_files.max(u32::try_from(files).unwrap_or(u32::MAX / 2).min(u32::MAX / 2));
        self.sent = self.sent.max(sent.min(1 << 60));
    }

    /// Bytes and files that count towards the session's limits.
    #[cfg(test)]
    pub fn counted(&self) -> (u64, u32) {
        (self.received, self.received_files)
    }

    /// Goes on over another channel, after `cut`.
    pub fn go_on(&mut self, wire: Arc<dyn Wire>) {
        self.wire = wire;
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
        if self.no_room_to_send() {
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
        // What did not go out may still be used by another file.
        let left = if state == "done" { 0 } else { o.size.saturating_sub(o.sent) };
        self.sent = self.sent.saturating_sub(left);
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
        }
    }

    // ----------------------------------------------------------- browsing

    /// On a thread of its own: a network drive whose computer is off can take minutes to answer.
    fn list(&mut self, id: u32, path: &str) -> Result<(), &'static str> {
        if !self.browse {
            return Err("not_allowed");
        }
        self.looks.retain(|(_, _, over)| Arc::strong_count(over) > 1);
        if self.looks.len() >= MAX_LOOKS {
            return Err("busy");
        }
        let target = if path.is_empty() { None } else { Some(disk::local_path(path)?) };
        // Whoever sets it first answers: the thread, or `tick` when that takes too long.
        let answered = Arc::new(AtomicBool::new(false));
        let (wire, mine) = (self.wire.clone(), answered.clone());
        let look = move || {
            let found = match &target {
                Some(folder) => disk::list(folder).map(|folder| (folder, Vec::new())),
                None => std::env::home_dir().ok_or("failed").and_then(|home| Ok((disk::list(&home)?, disk::places(&home)))),
            };
            if mine.swap(true, Ordering::SeqCst) {
                return;
            }
            let say = |message: &Control| serde_json::to_string(message).is_ok_and(|json| wire.send(json.as_bytes(), false));
            let (folder, mut places) = match found {
                Ok(found) => found,
                Err(code) => {
                    say(&Control::Refused { id, code: code.to_owned() });
                    return;
                }
            };
            let mut pieces = disk::pieces(folder.entries).into_iter().peekable();
            while let Some(entries) = pieces.next() {
                let (path, parent, places) = (folder.path.clone(), folder.parent.clone(), std::mem::take(&mut places));
                let makes = !places.is_empty();
                let last = pieces.peek().is_none();
                if !say(&Control::Listing { id, path, parent, places, entries, cut: folder.cut, last, makes }) {
                    break;
                }
            }
        };
        std::thread::Builder::new().name("remvanta-look".into()).spawn(look).map_err(|_| "failed")?;
        self.looks.push((id, Instant::now(), answered));
        Ok(())
    }

    /// Called every second. Answers for folders that do not. True: every look hangs and nothing else is under
    /// way, so this worker is of no more use.
    pub fn tick(&mut self) -> bool {
        self.looks.retain(|(_, _, over)| Arc::strong_count(over) > 1);
        for (id, since, answered) in &self.looks {
            if since.elapsed() > LOOK_AT_MOST && !answered.swap(true, Ordering::SeqCst) {
                self.say(&Control::Refused { id: *id, code: "timeout".into() });
            }
        }
        let hang = self.looks.iter().filter(|(_, since, _)| since.elapsed() > LOOK_AT_MOST).count();
        hang >= MAX_LOOKS && self.incoming.is_empty() && self.outgoing.is_empty()
    }

    /// Files that are on their way out. One that was stopped counts only as long as its thread holds on, and then
    /// not against the next.
    fn no_room_to_send(&self) -> bool {
        self.outgoing.values().filter(|o| !o.over).count() >= MAX_ACTIVE || self.outgoing.len() >= 4 * MAX_ACTIVE
    }

    /// Makes a folder for files that are sent next.
    fn make(&mut self, path: &str, name: &str) -> Result<String, &'static str> {
        if !self.browse {
            return Err("not_allowed");
        }
        let inside = disk::local_path(path)?;
        let name = safe_name(name).ok_or("bad_name")?;
        if self.received_files >= MAX_BROWSED {
            return Err("session_limit");
        }
        self.received_files += 1;
        disk::make_folder(&inside, name)?.to_str().map(str::to_owned).ok_or("bad_path")
    }

    /// Offers a file that the controller asked for by its path.
    fn fetch(&mut self, asked: u32, path: &str) -> Result<Update, &'static str> {
        if !self.browse {
            return Err("not_allowed");
        }
        if self.no_room_to_send() {
            return Err("busy");
        }
        let (file, name, size) = disk::open(&disk::local_path(path)?)?;
        if size > MAX_FILE {
            return Err("too_large");
        }
        if self.sent + size > MAX_SESSION {
            return Err("session_limit");
        }
        let id = self.next;
        if !self.say(&Control::Offer { id, name: name.clone(), size, answers: Some(asked), to: None }) {
            return Err("failed");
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
        Ok(update)
    }

    // ---------------------------------------------------------- receiving

    /// Where this file goes: the folder that was chosen for it, or the one for received files.
    fn folder(&self, i: &Incoming) -> PathBuf {
        i.to.clone().unwrap_or_else(|| self.dir.clone())
    }

    fn open(&mut self, id: u32) -> Result<(), &'static str> {
        let i = self.incoming.get(&id).ok_or("disk")?;
        let folder = self.folder(i);
        if i.to.is_none() {
            // The folder is this device's own choice. A link in its place could send files elsewhere.
            std::fs::create_dir_all(&folder).map_err(|_| "disk")?;
            if std::fs::symlink_metadata(&folder).map_err(|_| "disk")?.file_type().is_symlink() {
                return Err("disk");
            }
        }
        let (file, part) = Part::make(&folder, TEMP_PREFIX)?;
        self.incoming.get_mut(&id).ok_or("disk")?.writing = Some(Writing { file, part, hasher: Sha256::new(), got: 0, seq: 0 });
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
        if self.incoming.get(&id)?.writing.is_some() {
            return None;
        }
        // Room for this file, for what is still to come of the others, and a reserve. When
        // the system cannot say how much is free, the file is taken and a full disk shows
        // as `disk` while writing.
        let folder = self.folder(self.incoming.get(&id)?);
        if self.incoming.get(&id)?.to.is_none() {
            let _ = std::fs::create_dir_all(&folder);
        }
        let size = self.incoming.get(&id)?.size;
        let coming: u64 = self.incoming.values().filter_map(|i| i.writing.as_ref().map(|w| i.size.saturating_sub(w.got))).sum();
        if (self.space)(&folder).is_some_and(|free| free < size.saturating_add(coming).saturating_add(RESERVE)) {
            return self.fail_incoming(id, "no_space");
        }
        if let Err(code) = self.open(id) {
            return self.fail_incoming(id, code);
        }
        self.say(&Control::Accept { id });
        Some(Self::in_update(id, self.incoming.get(&id)?, "active", "", ""))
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
        if data.len() > if self.browse { 4 * disk::LONGEST_PATH } else { 2048 } {
            return None;
        }
        match serde_json::from_slice::<Control>(data).ok()? {
            Control::Offer { id, name, size, to, .. } => {
                if self.incoming.contains_key(&id) {
                    return None;
                }
                let to = match to.map(|to| if self.browse { disk::local_path(&to) } else { Err("not_allowed") }).transpose() {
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
                } else if self.received + size > MAX_SESSION || self.received_files >= if self.browse { MAX_BROWSED } else { MAX_FILES } {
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
                self.incoming.insert(id, Incoming { name, size, writing: None, shown: Instant::now(), to, told: 0 });
                if self.auto_accept {
                    self.accept(&format!("in-{id}"))
                } else {
                    Some(Self::in_update(id, self.incoming.get(&id)?, "offered", "", ""))
                }
            }
            Control::Done { id, sha256 } => {
                let i = self.incoming.get_mut(&id)?;
                let Some(mut w) = i.writing.take() else {
                    return self.fail_incoming(id, "bad_data");
                };
                let whole = w.got == i.size && w.file.flush().is_ok() && w.file.sync_all().is_ok();
                let matches = hex::encode(w.hasher.clone().finalize()) == sha256.to_ascii_lowercase();
                let name = i.name.clone();
                drop(w.file);
                if !whole || !matches {
                    drop(w.part);
                    return self.fail_incoming(id, if whole { "checksum" } else { "bad_data" });
                }
                let folder = self.folder(self.incoming.get(&id)?);
                // Whoever may read the folder may read the file: it was written as its owner's alone.
                #[cfg(unix)]
                {
                    use std::os::unix::fs::{MetadataExt, PermissionsExt};
                    if let Ok(about) = std::fs::metadata(&folder) {
                        let mode = 0o600 | (about.mode() & 0o044);
                        let _ = std::fs::set_permissions(w.part.path(), std::fs::Permissions::from_mode(mode));
                    }
                }
                let Ok(path) = w.part.keep(|attempt| free_path(&folder, &name, attempt)) else {
                    return self.fail_incoming(id, "disk");
                };
                mark_downloaded(&path);
                if self.browse {
                    // On the worker's own thread, which has nothing better to do.
                    if let Some(left) = self.completed.and_then(|last| APART.checked_sub(last.elapsed())) {
                        std::thread::sleep(left);
                    }
                    self.completed = Some(Instant::now());
                }
                let i = self.incoming.remove(&id)?;
                self.say(&Control::Saved { id });
                let mut update = Self::in_update(id, &i, "done", "", &path.to_string_lossy());
                update.done = i.size;
                Some(update)
            }
            Control::Cancel { id } => {
                let i = self.drop_incoming(id)?;
                self.received = self.received.saturating_sub(i.size);
                Some(Self::in_update(id, &i, "cancelled", "", ""))
            }
            Control::List { id, path } => {
                if let Err(code) = self.list(id, &path) {
                    self.say(&Control::Refused { id, code: code.to_owned() });
                }
                None
            }
            Control::Fetch { id, path } => match self.fetch(id, &path) {
                Ok(update) => Some(update),
                Err(code) => {
                    self.say(&Control::Refused { id, code: code.to_owned() });
                    None
                }
            },
            Control::Make { id, path, name } => {
                let answer = match self.make(&path, &name) {
                    Ok(path) => Control::Made { id, path },
                    Err(code) => Control::Refused { id, code: code.to_owned() },
                };
                self.say(&answer);
                None
            }
            // Answers to a browser. This side never asks.
            Control::Listing { .. } | Control::Made { .. } | Control::Refused { .. } | Control::Got { .. } | Control::Gone { .. } => None,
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
        let got = w.got;
        if i.to.is_some() && got - i.told >= TOLD_EVERY {
            i.told = got;
            if let Ok(json) = serde_json::to_string(&Control::Got { id, bytes: got }) {
                self.wire.send(json.as_bytes(), false);
            }
        }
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
    use crate::testfolder::TestFolder;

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
        Side { transfers: Transfers::new(dir.to_owned(), auto_accept, false, out.clone(), notify), out, news, updates: Vec::new() }
    }

    /// Passes messages both ways until nothing moves any more.
    fn settle(a: &mut Side, b: &mut Side) {
        let mut quiet = 0;
        // Half a second of quiet: a sending thread can be slow on a busy computer.
        while quiet < 50 {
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

    fn scratch(name: &str) -> TestFolder {
        let dir = TestFolder::new(name);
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
    }

    /// A host with `browse`, and what a page would send and get.
    fn browsed(dir: &Path) -> Side {
        let mut host = side(&dir.join("own"), true);
        host.transfers.browse = true;
        host
    }

    /// Lets a side work for a moment, whether it has something to say or not.
    fn work(host: &mut Side) {
        std::thread::sleep(Duration::from_millis(5));
        while let Ok(news) = host.news.try_recv() {
            host.updates.extend(host.transfers.progress(news));
        }
    }

    /// Sends one message that is answered, and gives the answer and what comes right after it. A busy computer takes
    /// its time: the answer is waited for, never a fixed time.
    fn page(host: &mut Side, message: serde_json::Value) -> Vec<serde_json::Value> {
        host.updates.extend(host.transfers.text(message.to_string().as_bytes()));
        // A long folder comes in pieces, and the last one says so.
        let ends = |data: &[u8]| serde_json::from_slice::<serde_json::Value>(data).unwrap()["last"] != false;
        let end = Instant::now() + Duration::from_secs(20);
        while !host.out.0.lock().unwrap().iter().any(|(data, binary)| !binary && ends(data)) {
            assert!(Instant::now() < end, "no answer to {message}");
            work(host);
        }
        for _ in 0..30 {
            work(host);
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
    }

    #[test]
    fn without_the_right_to_browse_nothing_of_the_disk_is_said() {
        let dir = scratch("nobrowse");
        let mut host = side(&dir.join("own"), true);
        for message in [
            serde_json::json!({"t": "list", "id": 1, "path": ""}),
            serde_json::json!({"t": "fetch", "id": 1, "path": "/etc/hosts"}),
            serde_json::json!({"t": "make", "id": 1, "path": dir.to_str(), "name": "x"}),
        ] {
            assert_eq!(page(&mut host, message)[0]["code"], "not_allowed");
        }
        let said = page(&mut host, serde_json::json!({"t": "offer", "id": 1, "name": "a", "size": 1, "to": dir.to_str()}));
        assert_eq!((&said[0]["t"], &said[0]["code"]), (&"reject".into(), &"not_allowed".into()));
    }

    #[test]
    fn a_folder_is_made_for_what_is_sent_next() {
        let dir = scratch("make");
        let mut host = browsed(&dir);
        let first = page(&mut host, serde_json::json!({"t": "list", "id": 1, "path": ""}));
        assert_eq!(first[0]["makes"], true, "a page can ask before it sends");
        let mut make =
            |path: &str, name: &str| page(&mut host, serde_json::json!({"t": "make", "id": 5, "path": path, "name": name})).remove(0);
        let to = dir.join("from");
        let made = make(to.to_str().unwrap(), "Photos");
        assert_eq!((&made["t"], &made["id"], made["path"].as_str()), (&"made".into(), &5.into(), to.join("Photos").to_str()));
        assert_eq!(make(to.to_str().unwrap(), "Photos")["path"].as_str(), to.join("Photos (2)").to_str());
        for (path, name, code) in [
            (to.to_str().unwrap(), "../up", "bad_name"),
            (to.to_str().unwrap(), ".ssh", "bad_name"),
            (to.to_str().unwrap(), "", "bad_name"),
            ("relative", "x", "bad_path"),
            (to.join("gone").to_str().unwrap(), "x", "not_found"),
        ] {
            let said = make(path, name);
            assert_eq!((&said["t"], &said["code"]), (&"refused".into(), &code.into()), "{path} {name}");
        }
        assert!(!dir.join("up").exists());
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
        host.transfers.text(serde_json::json!({"t": "cancel", "id": 3}).to_string().as_bytes());
        for _ in 0..30 {
            work(&mut host);
        }
        host.out.0.lock().unwrap().clear();
        page(&mut host, offer(4));
        host.transfers.binary(&chunk(4));
        drop(host);
        let end = Instant::now() + Duration::from_secs(20);
        while leftovers(&to).len() > 2 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(leftovers(&to), ["a (2).txt", "a.txt"]);
    }
}
