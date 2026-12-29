//! The files of a session with `browse` are the work of a program of its own.
//!
//! A service that shares a computer runs with its highest rights and reads what comes from the
//! network. It must not touch a path from far away itself: a link could lead anywhere. So it starts
//! this same program once more, as the person signed in at the screen, and passes the messages of the files
//! channel on to it (`Relay`). The worker (`serve`) opens, reads and writes, and the system decides what
//! that person may. A disk that never answers stops the worker, not the session.
//!
//! Between the two run two pipes with frames: the length (4 bytes, big-endian), a byte that says what it
//! is, and the message.

use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::files::{self, Transfers, Update, Wire};

/// The longest frame: a listing is the longest message.
const LONGEST: usize = 256 * 1024;
/// What may wait for a slow disk. A page sends only a few MB ahead of what is written, so more than
/// this is no page of ours.
const MOST_WAITING: usize = 16 << 20;
/// How much may wait in the data channel before the worker is made to wait.
const HIGH_WATER: u64 = 1 << 20;
/// How long a worker has to remove its unfinished files once its session is over.
const TO_TIDY: Duration = Duration::from_secs(3);

const TEXT: u8 = 0;
const BINARY: u8 = 1;
/// From the worker: a file changed how it stands.
const UPDATE: u8 = 2;
/// To the worker, before anything else: what the session has passed already (`files::Counts`).
const COUNTS: u8 = 3;
/// What each message counts for beside its bytes while it waits.
const EACH: usize = 64;

/// How often it is asked who is at the screen, and how old an answer may be before nothing passes on it.
const ASKED_EVERY: Duration = Duration::from_secs(1);
const TOO_OLD: Duration = Duration::from_secs(5);
/// How long files wait when it is not certain who is there: an open menu, an administrator's question.
const WAITS: Duration = Duration::from_secs(60);
/// The longest report about a file, and how many a second are passed on. The worker is the person's own
/// program: whatever they make of it, it must not fill the service's memory or the server's records.
const LONGEST_UPDATE: usize = 16 * 1024;
const UPDATES_A_SECOND: u32 = 40;

/// Who has the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Front {
    /// This person's own desktop is in front, unlocked.
    Person(String),
    /// Certainly nobody: locked, or the sign-in screen.
    Nobody,
    /// It cannot be said just now. Files wait.
    Unsure,
}

/// The two pipes of a worker that runs, and how to end it.
pub struct Running {
    pub to: Box<dyn Write + Send>,
    pub from: Box<dyn Read + Send>,
    /// Ends it at once, if it still runs. It had time to end by itself.
    pub end: Box<dyn FnOnce() + Send>,
}

/// How this program gets a worker, and when.
pub trait FilesWorker: Send + Sync {
    /// Who has the screen. Asked every second while files are used, on a thread that may wait.
    fn front(&self) -> Front;
    /// Starts a worker as this person, whom `front` named a moment ago. If somebody else has the screen now, it
    /// starts none. It may take a few seconds.
    fn start(&self, person: &str) -> Result<Running, String>;
}

#[derive(Clone)]
pub struct Worker(pub Arc<dyn FilesWorker>);

impl std::fmt::Debug for Worker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Worker")
    }
}

fn write_frame(to: &mut dyn Write, kind: u8, data: &[u8]) -> std::io::Result<()> {
    // In one piece: small writes would each wake the other side.
    let mut frame = Vec::with_capacity(5 + data.len());
    frame.extend_from_slice(&(data.len() as u32).to_be_bytes());
    frame.push(kind);
    frame.extend_from_slice(data);
    to.write_all(&frame)?;
    to.flush()
}

fn read_frame(from: &mut dyn Read) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    from.read_exact(&mut head)?;
    let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if length > LONGEST {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; length];
    from.read_exact(&mut data)?;
    Ok((head[4], data))
}

/// A file's state as it goes over the pipe.
#[derive(Serialize, Deserialize)]
struct Told {
    id: String,
    receiving: bool,
    name: String,
    size: u64,
    done: u64,
    state: String,
    error: String,
    path: String,
}

impl Told {
    fn of(u: Update) -> Told {
        let receiving = u.direction == "receiving";
        Told { id: u.id, receiving, name: u.name, size: u.size, done: u.done, state: u.state.to_owned(), error: u.error, path: u.path }
    }

    fn update(self) -> Option<Update> {
        let state = ["offered", "active", "done", "failed", "cancelled"].into_iter().find(|state| *state == self.state)?;
        // The worker's word: only what can be true is passed on.
        if self.size > files::MAX_FILE || self.done > self.size || self.id.len() > 16 || self.error.len() > 32 {
            return None;
        }
        let direction = if self.receiving { "receiving" } else { "sending" };
        Some(Update {
            id: self.id,
            direction,
            name: self.name,
            size: self.size,
            done: self.done,
            state,
            error: self.error,
            path: self.path,
        })
    }
}

// ---------------------------------------------------------------- the worker's side

struct Out(Mutex<Box<dyn Write + Send>>, AtomicBool);

impl Out {
    fn frame(&self, kind: u8, data: &[u8]) -> bool {
        let fine = !self.1.load(Ordering::Relaxed) && self.0.lock().is_ok_and(|mut to| write_frame(&mut **to, kind, data).is_ok());
        if !fine {
            self.1.store(true, Ordering::Relaxed);
        }
        fine
    }
}

impl Wire for Out {
    fn send(&self, data: &[u8], binary: bool) -> bool {
        self.frame(if binary { BINARY } else { TEXT }, data)
    }

    /// Nothing waits here: a full pipe makes the writer wait.
    fn buffered(&self) -> u64 {
        0
    }
}

/// The worker: does what the messages say until the other end closes, then removes what is not complete.
pub fn serve(mut from: impl Read + Send + 'static, to: impl Write + Send + 'static) {
    enum Next {
        Message(u8, Vec<u8>),
        News(files::Progress),
        End,
    }
    let out = Arc::new(Out(Mutex::new(Box::new(to)), AtomicBool::new(false)));
    // Few places: a disk that is slower than the network makes the other end wait.
    let (tell, next) = mpsc::sync_channel(32);
    // Set as soon as the other end closed: what still stands in the queue then is not carried out.
    let closed = Arc::new(AtomicBool::new(false));
    let closes = closed.clone();
    let news = tell.clone();
    let notify: files::Notify = Arc::new(move |progress| drop(news.send(Next::News(progress))));
    std::thread::spawn(move || {
        while let Ok((kind, data)) = read_frame(&mut from) {
            if tell.send(Next::Message(kind, data)).is_err() {
                return;
            }
        }
        closes.store(true, Ordering::SeqCst);
        let _ = tell.send(Next::End);
    });
    // Only for a file without a chosen folder, which a page with `browse` never sends.
    let folder = std::env::home_dir().map_or_else(PathBuf::new, |home| home.join("Downloads"));
    let mut transfers = Transfers::new(folder, true, true, out.clone(), notify);
    loop {
        let update = match next.recv_timeout(Duration::from_secs(1)) {
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Folders that do not answer hold their threads. With nothing else to do, a new worker is better.
                if transfers.tick() {
                    return;
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(_) if closed.load(Ordering::SeqCst) => break,
            Ok(next) => match next {
                Next::Message(BINARY, data) => transfers.binary(&data),
                Next::Message(COUNTS, data) => {
                    transfers.begin_from(&data);
                    None
                }
                Next::Message(_, data) => transfers.text(&data),
                Next::News(progress) => transfers.progress(progress),
                Next::End => break,
            },
        };
        if let Some(update) = update
            && let Ok(json) = serde_json::to_vec(&Told::of(update))
        {
            out.frame(UPDATE, &json);
        }
    }
}

/// A worker inside this process, on threads of its own: for a program that is the person already and may not
/// start another, such as the test agent.
pub struct Inside;

impl FilesWorker for Inside {
    fn front(&self) -> Front {
        Front::Person("here".into())
    }

    fn start(&self, _person: &str) -> Result<Running, String> {
        let (their_in, to) = std::io::pipe().map_err(|e| e.to_string())?;
        let (from, their_out) = std::io::pipe().map_err(|e| e.to_string())?;
        std::thread::Builder::new().name("remvanta-files".into()).spawn(move || serve(their_in, their_out)).map_err(|e| e.to_string())?;
        Ok(Running { to: Box::new(to), from: Box::new(from), end: Box::new(|| {}) })
    }
}

// ---------------------------------------------------------------- the session's side

const OPEN: u8 = 0;
const PAUSED: u8 = 1;
const OVER: u8 = 2;

/// What the threads of a relay share.
struct Shared {
    state: AtomicU8,
    /// Bytes that wait for the worker, and something for each message.
    waiting: AtomicUsize,
    /// What the session has passed, by all of its workers.
    counts: Arc<files::Counts>,
    /// When it was last known who has the screen.
    asked: Mutex<Instant>,
}

impl Shared {
    /// Waits until messages may pass. False: it is over.
    fn may_pass(&self) -> bool {
        loop {
            match self.state.load(Ordering::SeqCst) {
                OVER => return false,
                OPEN if self.asked.lock().is_ok_and(|asked| asked.elapsed() < TOO_OLD) => return true,
                _ => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    /// Ends it. True for the one who did.
    fn end(&self) -> bool {
        self.state.swap(OVER, Ordering::SeqCst) != OVER
    }

    fn over(&self) -> bool {
        self.state.load(Ordering::SeqCst) == OVER
    }
}

/// Passes the messages of one session on to its worker and back. Dropping it ends the worker: nothing
/// that still waits is carried out.
///
/// Three threads: one writes to the worker, one reads from it, and one asks who has the screen and ends the
/// worker. So a disk that never answers holds up the first two at most, until the third ends the worker.
pub struct Relay {
    messages: mpsc::Sender<(u8, Vec<u8>)>,
    shared: Arc<Shared>,
    pub since: Instant,
}

/// Whose files a session saw first. It never sees another person's.
pub type FirstPerson = Arc<Mutex<Option<String>>>;

impl Relay {
    pub fn start(
        worker: Worker,
        first: FirstPerson,
        counts: Arc<files::Counts>,
        wire: Arc<dyn Wire>,
        updates: impl Fn(Update) + Send + 'static,
    ) -> Relay {
        let (messages, next) = mpsc::channel::<(u8, Vec<u8>)>();
        let (state, asked) = (AtomicU8::new(PAUSED), Mutex::new(Instant::now()));
        let shared = Arc::new(Shared { state, waiting: AtomicUsize::new(0), counts, asked });
        let ours = shared.clone();
        let spawned = std::thread::Builder::new().name("remvanta-relay".into()).spawn(move || {
            if let Err(code) = relay(&worker, &first, next, &ours, &wire, updates)
                && ours.end()
            {
                wire.send(files::gone(code).as_bytes(), false);
            }
        });
        if spawned.is_err() {
            shared.end();
        }
        Relay { messages, shared, since: Instant::now() }
    }

    /// False when it is over, or so far behind that this is no page that keeps to the rules.
    pub fn message(&self, data: &[u8], binary: bool) -> bool {
        let size = data.len() + EACH;
        if self.shared.over() || self.shared.waiting.load(Ordering::SeqCst) + size > MOST_WAITING {
            return false;
        }
        // It says nothing.
        if data.is_empty() {
            return true;
        }
        self.shared.waiting.fetch_add(size, Ordering::SeqCst);
        self.messages.send((if binary { BINARY } else { TEXT }, data.to_vec())).is_ok()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.shared.end();
    }
}

/// Runs a relay until it is over. An error is what the page is told, if it was not this side that ended it.
fn relay(
    worker: &Worker,
    first: &FirstPerson,
    next: mpsc::Receiver<(u8, Vec<u8>)>,
    shared: &Arc<Shared>,
    wire: &Arc<dyn Wire>,
    updates: impl Fn(Update) + Send + 'static,
) -> Result<(), &'static str> {
    // Whoever is asked for an administrator's yes just now is given a moment.
    let since = Instant::now();
    let person = loop {
        match worker.0.front() {
            Front::Person(person) => break person,
            Front::Unsure if since.elapsed() < TOO_OLD && !shared.over() => std::thread::sleep(ASKED_EVERY / 2),
            _ => return Err("nobody"),
        }
    };
    if *first.lock().map_err(|_| "failed")?.get_or_insert_with(|| person.clone()) != person {
        return Err("nobody");
    }
    let Running { mut to, from, end } = worker.0.start(&person).map_err(|error| {
        log!("files: no worker could be started: {error}");
        "failed"
    })?;
    let (tidy, tidied) = mpsc::channel::<()>();
    let (reads, sends) = (shared.clone(), wire.clone());
    let reader = std::thread::Builder::new().name("remvanta-relay-in".into()).spawn(move || {
        let _tidy = tidy;
        pass_on(from, &*sends, &reads, updates);
        // Not asked to end: it broke.
        if reads.end() {
            sends.send(files::gone("failed").as_bytes(), false);
        }
    });
    let writes = shared.clone();
    let writer = std::thread::Builder::new().name("remvanta-relay-out".into()).spawn(move || {
        // The session's limits hold for all of its workers together.
        if write_frame(&mut *to, COUNTS, &writes.counts.now()).is_err() {
            return;
        }
        loop {
            match next.recv_timeout(Duration::from_millis(200)) {
                Ok((kind, data)) => {
                    // Looked at right before each one: what still waits when it is over is not carried out.
                    if !writes.may_pass() {
                        return;
                    }
                    writes.counts.comes(&data, kind == BINARY);
                    if write_frame(&mut *to, kind, &data).is_err() {
                        return;
                    }
                    writes.waiting.fetch_sub(data.len() + EACH, Ordering::SeqCst);
                }
                Err(mpsc::RecvTimeoutError::Timeout) if !writes.over() => {}
                // The closed pipe tells the worker that it is over.
                Err(_) => return,
            }
        }
    });
    let ended = if reader.is_ok() && writer.is_ok() { watch(worker, &person, shared) } else { Err("failed") };
    // Told before the worker is waited for: the page need not wait too.
    if let Err(code) = ended
        && shared.end()
    {
        wire.send(files::gone(code).as_bytes(), false);
    }
    let _ = tidied.recv_timeout(TO_TIDY);
    end();
    Ok(())
}

/// Files stop when the person's own desktop is certainly no longer in front, and wait while that is not certain.
/// Asked first right away: starting the worker took time, and nothing passes before the answer.
fn watch(worker: &Worker, person: &str, shared: &Shared) -> Result<(), &'static str> {
    let mut unsure: Option<Instant> = None;
    let mut last_asked: Option<Instant> = None;
    while !shared.over() {
        if last_asked.is_some_and(|asked| asked.elapsed() < ASKED_EVERY) {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        // The answer is as old as the question.
        let asked = Instant::now();
        let front = worker.0.front();
        last_asked = Some(Instant::now());
        let state = match front {
            Front::Person(now) if now == person => {
                unsure = None;
                OPEN
            }
            Front::Unsure if unsure.get_or_insert(asked).elapsed() < WAITS => PAUSED,
            _ => return Err("nobody"),
        };
        if let Ok(mut last) = shared.asked.lock() {
            *last = asked;
        }
        // Never back from "over".
        let _ = shared.state.try_update(Ordering::SeqCst, Ordering::SeqCst, |now| (now != OVER).then_some(state));
    }
    Ok(())
}

/// What the worker says goes to the other computer, no faster than that takes it.
fn pass_on(mut from: Box<dyn Read + Send>, wire: &dyn Wire, shared: &Shared, updates: impl Fn(Update)) {
    // Counted apart for "active", "done" and the rest: many of one kind must not hide another.
    let (mut second, mut told) = (Instant::now(), [0; 3]);
    // The files that are under way: only one of those can be done, and once.
    let mut under_way = std::collections::HashSet::new();
    while let Ok((kind, data)) = read_frame(&mut *from) {
        // Read on after the end, so that a worker that still writes is not stuck and can tidy up.
        if shared.over() {
            continue;
        }
        if kind == UPDATE {
            if second.elapsed() >= Duration::from_secs(1) {
                (second, told) = (Instant::now(), [0; 3]);
            }
            let update = (data.len() <= LONGEST_UPDATE).then(|| serde_json::from_slice::<Told>(&data).ok());
            if let Some(update) = update.flatten().and_then(Told::update) {
                let kind = match update.state {
                    "offered" | "active" => 0,
                    "done" => 1,
                    _ => 2,
                };
                told[kind] += 1;
                let known = match update.state {
                    "offered" | "active" => under_way.len() < 16 && (under_way.insert(update.id.clone()) || true),
                    _ => under_way.remove(&update.id) || update.state != "done",
                };
                if known && told[kind] <= UPDATES_A_SECOND {
                    updates(update);
                }
            }
            continue;
        }
        if !matches!(kind, TEXT | BINARY) {
            continue;
        }
        while wire.buffered() > HIGH_WATER && !shared.over() {
            std::thread::sleep(Duration::from_millis(5));
        }
        if shared.may_pass() {
            shared.counts.goes(&data, kind == BINARY);
            wire.send(&data, kind == BINARY);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::testfolder::TestFolder;

    #[derive(Default)]
    struct Page(Mutex<Vec<(Vec<u8>, bool)>>);
    impl Wire for Page {
        fn send(&self, data: &[u8], binary: bool) -> bool {
            self.0.lock().unwrap().push((data.to_vec(), binary));
            true
        }
        fn buffered(&self) -> u64 {
            0
        }
    }

    impl Page {
        /// The first message of this kind, once it came.
        fn hears(&self, kind: &str) -> serde_json::Value {
            let since = Instant::now();
            while since.elapsed() < Duration::from_secs(5) {
                let found = self.0.lock().unwrap().iter().filter(|(_, binary)| !binary).find_map(|(data, _)| {
                    let value: serde_json::Value = serde_json::from_slice(data).unwrap();
                    (value["t"] == kind).then_some(value)
                });
                if let Some(found) = found {
                    return found;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("no {kind} came");
        }
    }

    fn text(relay: &Relay, message: serde_json::Value) -> bool {
        relay.message(message.to_string().as_bytes(), false)
    }

    #[test]
    fn a_file_goes_through_the_worker_and_what_is_not_complete_is_removed_at_the_end() {
        let dir = TestFolder::new("worker");
        std::fs::write(dir.join("a.txt"), b"hello").unwrap();
        let page = Arc::new(Page::default());
        let updates = Arc::new(Mutex::new(Vec::new()));
        let seen = updates.clone();
        let relay = Relay::start(Worker(Arc::new(Inside)), FirstPerson::default(), Arc::default(), page.clone(), move |u| {
            seen.lock().unwrap().push(u.state)
        });
        assert!(text(&relay, serde_json::json!({"t": "fetch", "id": 1, "path": dir.join("a.txt").to_str()})));
        let offer = page.hears("offer");
        text(&relay, serde_json::json!({"t": "accept", "id": offer["id"]}));
        page.hears("done");
        assert!(page.0.lock().unwrap().iter().any(|(data, binary)| *binary && &data[8..] == b"hello"));
        text(&relay, serde_json::json!({"t": "saved", "id": offer["id"]}));

        text(&relay, serde_json::json!({"t": "offer", "id": 2, "name": "b.txt", "size": 9, "to": dir.to_str()}));
        page.hears("accept");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "the part of the second file");
        drop(relay);
        let since = Instant::now();
        while std::fs::read_dir(&dir).unwrap().count() > 1 {
            assert!(since.elapsed() < Duration::from_secs(5), "the part stays");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(updates.lock().unwrap().contains(&"done"));
    }

    #[test]
    fn a_worker_that_does_not_start_ends_or_hangs_is_told_and_blocks_nothing() {
        struct Broken(u8);
        impl FilesWorker for Broken {
            fn front(&self) -> Front {
                Front::Person("me".into())
            }
            fn start(&self, _person: &str) -> Result<Running, String> {
                match self.0 {
                    0 => Err("no".into()),
                    // Ends at once.
                    1 => Ok(Running { to: Box::new(std::io::sink()), from: Box::new(std::io::empty()), end: Box::new(|| {}) }),
                    // Takes nothing and says nothing, until it is ended.
                    _ => {
                        let (hold, to) = std::io::pipe().unwrap();
                        let (from, hold_too) = std::io::pipe().unwrap();
                        Ok(Running {
                            to: Box::new(to),
                            from: Box::new(from),
                            end: Box::new(move || drop((hold, hold_too, ENDED.swap(true, Ordering::SeqCst)))),
                        })
                    }
                }
            }
        }
        static ENDED: AtomicBool = AtomicBool::new(false);
        for how in [0, 1] {
            let page = Arc::new(Page::default());
            let relay = Relay::start(Worker(Arc::new(Broken(how))), FirstPerson::default(), Arc::default(), page.clone(), |_| {});
            assert_eq!(page.hears("gone")["code"], "failed");
            assert!(!relay.message(b"{}", false));
        }
        let relay = Relay::start(Worker(Arc::new(Broken(2))), FirstPerson::default(), Arc::default(), Arc::new(Page::default()), |_| {});
        let piece = vec![0u8; 32 * 1024];
        let since = Instant::now();
        let taken = (0..2000).take_while(|_| relay.message(&piece, true)).count();
        assert!(taken < 1000, "it would take everything into memory");
        assert!(since.elapsed() < Duration::from_secs(1), "nothing waits for the disk");
        // The writer hangs in the full pipe now. The worker is ended all the same.
        std::thread::sleep(Duration::from_millis(300));
        drop(relay);
        let since = Instant::now();
        while !ENDED.load(Ordering::SeqCst) {
            assert!(since.elapsed() < TO_TIDY + Duration::from_secs(2), "a worker that hangs is never ended");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A screen whose front the test sets, with a worker that repeats what it is told.
    struct Screen(Mutex<Front>);
    impl FilesWorker for Screen {
        fn front(&self) -> Front {
            self.0.lock().unwrap().clone()
        }
        fn start(&self, _person: &str) -> Result<Running, String> {
            let (from, to) = std::io::pipe().unwrap();
            Ok(Running { to: Box::new(to), from: Box::new(from), end: Box::new(|| {}) })
        }
    }

    #[test]
    fn files_wait_while_it_is_not_certain_who_is_there_and_end_when_the_screen_is_locked() {
        let screen = Arc::new(Screen(Mutex::new(Front::Person("me".into()))));
        let (page, first) = (Arc::new(Page::default()), FirstPerson::default());
        let relay = Relay::start(Worker(screen.clone()), first.clone(), Arc::default(), page.clone(), |_| {});
        text(&relay, serde_json::json!({"t": "one"}));
        page.hears("one");

        *screen.0.lock().unwrap() = Front::Unsure;
        std::thread::sleep(ASKED_EVERY * 2);
        text(&relay, serde_json::json!({"t": "two"}));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(page.0.lock().unwrap().len(), 1, "nothing passes meanwhile");
        *screen.0.lock().unwrap() = Front::Person("me".into());
        page.hears("two");

        *screen.0.lock().unwrap() = Front::Nobody;
        assert_eq!(page.hears("gone")["code"], "nobody");
        assert!(!relay.message(b"{}", false));

        // Somebody else signs in: this session sees nothing of theirs.
        *screen.0.lock().unwrap() = Front::Person("other".into());
        let page = Arc::new(Page::default());
        let _relay = Relay::start(Worker(screen), first, Arc::default(), page.clone(), |_| {});
        assert_eq!(page.hears("gone")["code"], "nobody");
    }

    #[test]
    fn nothing_passes_when_the_screen_is_locked_while_the_worker_starts() {
        struct Slow(Mutex<Front>);
        impl FilesWorker for Slow {
            fn front(&self) -> Front {
                self.0.lock().unwrap().clone()
            }
            fn start(&self, person: &str) -> Result<Running, String> {
                *self.0.lock().unwrap() = Front::Nobody;
                Inside.start(person)
            }
        }
        let dir = TestFolder::new("locked");
        let page = Arc::new(Page::default());
        let relay = Relay::start(
            Worker(Arc::new(Slow(Mutex::new(Front::Person("me".into()))))),
            FirstPerson::default(),
            Arc::default(),
            page.clone(),
            |_| {},
        );
        text(&relay, serde_json::json!({"t": "offer", "id": 1, "name": "a.txt", "size": 9, "to": dir.to_str()}));
        assert_eq!(page.hears("gone")["code"], "nobody");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(page.0.lock().unwrap().len(), 1, "nothing but the end was said");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn many_tiny_messages_have_an_end_too() {
        let screen = Worker(Arc::new(Screen(Mutex::new(Front::Unsure))));
        let relay = Relay::start(screen, FirstPerson::default(), Arc::default(), Arc::new(Page::default()), |_| {});
        let taken = (0..1_000_000).take_while(|_| relay.message(b"x", true)).count();
        assert!(taken * 64 <= MOST_WAITING, "{taken} messages wait");
        let relay = Relay::start(
            Worker(Arc::new(Screen(Mutex::new(Front::Unsure)))),
            FirstPerson::default(),
            Arc::default(),
            Arc::new(Page::default()),
            |_| {},
        );
        assert!((0..1_000_000).all(|_| relay.message(b"", true)), "an empty one is left out");
        assert_eq!(relay.shared.waiting.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn what_waits_when_it_is_over_is_not_carried_out() {
        let screen = Arc::new(Screen(Mutex::new(Front::Person("me".into()))));
        let page = Arc::new(Page::default());
        let relay = Relay::start(Worker(screen.clone()), FirstPerson::default(), Arc::default(), page.clone(), |_| {});
        text(&relay, serde_json::json!({"t": "one"}));
        page.hears("one");
        *screen.0.lock().unwrap() = Front::Unsure;
        std::thread::sleep(ASKED_EVERY * 2);
        text(&relay, serde_json::json!({"t": "two"}));
        *screen.0.lock().unwrap() = Front::Person("me".into());
        drop(relay);
        std::thread::sleep(ASKED_EVERY * 2);
        assert_eq!(page.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_workers_word_about_files_is_bounded() {
        let frame = |id: &str, state: &str, size: u64| {
            let told = Told {
                id: id.into(),
                receiving: true,
                name: "a".into(),
                size,
                done: size,
                state: state.into(),
                error: String::new(),
                path: String::new(),
            };
            serde_json::to_vec(&told).unwrap()
        };
        let mut said = Vec::new();
        for (id, state, size) in
            [("in-1", "done", 5), ("in-2", "active", 5), ("in-2", "done", 5), ("in-2", "done", 5), ("in-3", "active", u64::MAX)]
        {
            write_frame(&mut said, UPDATE, &frame(id, state, size)).unwrap();
        }
        for _ in 0..500 {
            write_frame(&mut said, UPDATE, &frame("in-4", "active", 5)).unwrap();
        }
        // Many words about one thing do not hide that it is done.
        write_frame(&mut said, UPDATE, &frame("in-4", "done", 5)).unwrap();
        let heard = Mutex::new(Vec::new());
        let shared =
            Shared { state: AtomicU8::new(OPEN), waiting: AtomicUsize::new(0), counts: Arc::default(), asked: Mutex::new(Instant::now()) };
        pass_on(Box::new(std::io::Cursor::new(said)), &Page::default(), &shared, |u| heard.lock().unwrap().push((u.id, u.state)));
        let heard = heard.into_inner().unwrap();
        assert_eq!(heard.iter().filter(|(_, state)| *state == "done").count(), 2);
        assert!(heard.len() as u32 <= UPDATES_A_SECOND + 2);
    }

    #[test]
    fn a_new_worker_goes_on_with_the_sessions_counts() {
        let dir = TestFolder::new("counts");
        std::fs::write(dir.join("a.txt"), b"hello").unwrap();
        let counts = Arc::new(files::Counts::default());
        let start = || {
            let page = Arc::new(Page::default());
            (Relay::start(Worker(Arc::new(Inside)), FirstPerson::default(), counts.clone(), page.clone(), |_| {}), page)
        };
        let make = |relay: &Relay, id: u32| {
            text(relay, serde_json::json!({"t": "make", "id": id, "path": dir.to_str(), "name": "folder"}));
        };
        let (relay, page) = start();
        make(&relay, 1);
        page.hears("made");
        text(&relay, serde_json::json!({"t": "fetch", "id": 2, "path": dir.join("a.txt").to_str()}));
        let offer = page.hears("offer");
        text(&relay, serde_json::json!({"t": "accept", "id": offer["id"]}));
        page.hears("done");
        text(&relay, serde_json::json!({"t": "offer", "id": 3, "name": "b.txt", "size": 9, "to": dir.to_str()}));
        page.hears("accept");
        relay.message(&[&[0, 0, 0, 3, 0, 0, 0, 0][..], b"123456789"].concat(), true);
        text(&relay, serde_json::json!({"t": "list", "id": 4, "path": dir.to_str()}));
        page.hears("listing");
        assert_eq!(counts.all(), (9, 2, 5), "bytes received, files and folders, bytes sent");

        // Up to the limit, and over it with another worker.
        counts.raise(0, 9_997, 0);
        drop(relay);
        let (relay, page) = start();
        make(&relay, 5);
        page.hears("made");
        drop(relay);
        let (relay, page) = start();
        make(&relay, 6);
        assert_eq!(page.hears("refused")["code"], "session_limit");
        // The bytes too, in both directions.
        counts.raise(5 << 30, 0, 5 << 30);
        drop(relay);
        let (relay, page) = start();
        text(&relay, serde_json::json!({"t": "fetch", "id": 7, "path": dir.join("a.txt").to_str()}));
        assert_eq!(page.hears("refused")["code"], "session_limit");
        text(&relay, serde_json::json!({"t": "offer", "id": 8, "name": "c.txt", "size": 9, "to": dir.to_str()}));
        assert_eq!(page.hears("reject")["code"], "session_limit");
    }

    #[test]
    fn a_frame_that_is_too_long_ends_the_talk() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, TEXT, b"hi").unwrap();
        assert_eq!(read_frame(&mut &bytes[..]).unwrap(), (TEXT, b"hi".to_vec()));
        bytes[0] = 0xff;
        assert!(read_frame(&mut &bytes[..]).is_err());
    }
}
