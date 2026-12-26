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
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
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

/// The two pipes of a worker that runs, and how to end it.
pub struct Running {
    pub to: Box<dyn Write + Send>,
    pub from: Box<dyn Read + Send>,
    /// Ends it at once, if it still runs. It had time to end by itself.
    pub end: Box<dyn FnOnce() + Send>,
}

/// How this program gets a worker, and when.
pub trait FilesWorker: Send + Sync {
    /// Who is signed in at the screen, with their own desktop in front and unlocked. None: nobody, or not known. It is
    /// asked every second while files are used.
    fn who(&self) -> Option<String>;
    /// Starts a worker as that person. It may take a few seconds.
    fn start(&self) -> Result<Running, String>;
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
    let news = tell.clone();
    let notify: files::Notify = Arc::new(move |progress| drop(news.send(Next::News(progress))));
    std::thread::spawn(move || {
        while let Ok((kind, data)) = read_frame(&mut from) {
            if tell.send(Next::Message(kind, data)).is_err() {
                return;
            }
        }
        let _ = tell.send(Next::End);
    });
    // Only for a file without a chosen folder, which a page with `browse` never sends.
    let folder = std::env::home_dir().map_or_else(PathBuf::new, |home| home.join("Downloads"));
    let mut transfers = Transfers::new(folder, true, true, out.clone(), notify);
    while let Ok(next) = next.recv() {
        let update = match next {
            Next::Message(BINARY, data) => transfers.binary(&data),
            Next::Message(_, data) => transfers.text(&data),
            Next::News(progress) => transfers.progress(progress),
            Next::End => break,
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
    fn who(&self) -> Option<String> {
        Some("here".into())
    }

    fn start(&self) -> Result<Running, String> {
        let (their_in, to) = std::io::pipe().map_err(|e| e.to_string())?;
        let (from, their_out) = std::io::pipe().map_err(|e| e.to_string())?;
        std::thread::Builder::new().name("remvanta-files".into()).spawn(move || serve(their_in, their_out)).map_err(|e| e.to_string())?;
        Ok(Running { to: Box::new(to), from: Box::new(from), end: Box::new(|| {}) })
    }
}

// ---------------------------------------------------------------- the session's side

/// Passes the messages of one session on to its worker and back. Dropping it ends the worker.
pub struct Relay {
    messages: Option<mpsc::Sender<(u8, Vec<u8>)>>,
    waiting: Arc<AtomicUsize>,
    over: Arc<AtomicBool>,
    /// Whose worker it is. Somebody else who signs in gets one of their own, and only in a new session.
    pub who: String,
}

impl Relay {
    pub fn start(worker: Worker, who: String, wire: Arc<dyn Wire>, updates: impl Fn(Update) + Send + 'static) -> Relay {
        let (messages, next) = mpsc::channel::<(u8, Vec<u8>)>();
        let (waiting, over) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (left, done) = (waiting.clone(), over.clone());
        let spawned = std::thread::Builder::new().name("remvanta-relay".into()).spawn(move || {
            let mut running = match worker.0.start() {
                Ok(running) => running,
                Err(error) => {
                    log!("files: no worker could be started: {error}");
                    done.store(true, Ordering::SeqCst);
                    wire.send(files::gone("failed").as_bytes(), false);
                    return;
                }
            };
            let (from, ended) = (running.from, done.clone());
            let (tidy, tidied) = mpsc::channel::<()>();
            let reader = std::thread::Builder::new().name("remvanta-relay-in".into()).spawn(move || {
                let _tidy = tidy;
                pass_on(from, &*wire, &ended, updates);
                // Not asked to end: it broke.
                if !ended.swap(true, Ordering::SeqCst) {
                    wire.send(files::gone("failed").as_bytes(), false);
                }
            });
            if reader.is_ok() {
                while let Ok((kind, data)) = next.recv() {
                    let fine = write_frame(&mut *running.to, kind, &data).is_ok();
                    left.fetch_sub(data.len(), Ordering::SeqCst);
                    if !fine {
                        break;
                    }
                }
            }
            // The closed pipe tells the worker that it is over. It gets a moment to tidy up.
            drop(running.to);
            let _ = tidied.recv_timeout(TO_TIDY);
            (running.end)();
        });
        if spawned.is_err() {
            over.store(true, Ordering::SeqCst);
        }
        Relay { messages: Some(messages), waiting, over, who }
    }

    /// False when the worker is gone, or so far behind that this is no page that keeps to the rules.
    pub fn message(&self, data: &[u8], binary: bool) -> bool {
        if self.over.load(Ordering::SeqCst) || self.waiting.load(Ordering::SeqCst) + data.len() > MOST_WAITING {
            return false;
        }
        self.waiting.fetch_add(data.len(), Ordering::SeqCst);
        self.messages.as_ref().is_some_and(|messages| messages.send((if binary { BINARY } else { TEXT }, data.to_vec())).is_ok())
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        self.messages = None;
    }
}

/// What the worker says goes to the other computer, no faster than that takes it.
fn pass_on(mut from: Box<dyn Read + Send>, wire: &dyn Wire, over: &AtomicBool, updates: impl Fn(Update)) {
    while let Ok((kind, data)) = read_frame(&mut *from) {
        // Read on after the end, so that a worker that still writes is not stuck and can tidy up.
        if over.load(Ordering::SeqCst) {
            continue;
        }
        if kind == UPDATE {
            if let Some(update) = serde_json::from_slice::<Told>(&data).ok().and_then(Told::update) {
                updates(update);
            }
            continue;
        }
        while wire.buffered() > HIGH_WATER && !over.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        wire.send(&data, kind == BINARY);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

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
        let dir = std::env::temp_dir().join(format!("remvanta-worker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"hello").unwrap();
        let page = Arc::new(Page::default());
        let updates = Arc::new(Mutex::new(Vec::new()));
        let seen = updates.clone();
        let relay = Relay::start(Worker(Arc::new(Inside)), "me".into(), page.clone(), move |u| seen.lock().unwrap().push(u.state));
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
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_worker_that_does_not_start_ends_or_hangs_is_told_and_blocks_nothing() {
        struct Broken(u8);
        impl FilesWorker for Broken {
            fn who(&self) -> Option<String> {
                None
            }
            fn start(&self) -> Result<Running, String> {
                match self.0 {
                    0 => Err("no".into()),
                    // Ends at once.
                    1 => Ok(Running { to: Box::new(std::io::sink()), from: Box::new(std::io::empty()), end: Box::new(|| {}) }),
                    // Takes nothing and says nothing.
                    _ => {
                        let (hold, to) = std::io::pipe().unwrap();
                        let (from, hold_too) = std::io::pipe().unwrap();
                        Ok(Running { to: Box::new(to), from: Box::new(from), end: Box::new(move || drop((hold, hold_too))) })
                    }
                }
            }
        }
        for how in [0, 1] {
            let page = Arc::new(Page::default());
            let relay = Relay::start(Worker(Arc::new(Broken(how))), "me".into(), page.clone(), |_| {});
            assert_eq!(page.hears("gone")["code"], "failed");
            assert!(!relay.message(b"{}", false));
        }
        let relay = Relay::start(Worker(Arc::new(Broken(2))), "me".into(), Arc::new(Page::default()), |_| {});
        let piece = vec![0u8; 32 * 1024];
        let since = Instant::now();
        let taken = (0..2000).take_while(|_| relay.message(&piece, true)).count();
        assert!(taken < 1000, "it would take everything into memory");
        assert!(since.elapsed() < Duration::from_secs(1), "nothing waits for the disk");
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
