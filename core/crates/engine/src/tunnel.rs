//! A session's path through the server: a second WebSocket, on which the server passes sealed
//! frames between this computer and the page. It cannot read them. The keys are in
//! `remvanta_protocol::tunnel`, and what the frames carry is in `contracts/control.md`.
//!
//! A `Tunnel` is one connection with keys of its own, and is never dialled again. Nothing leaves
//! before `open` gave it the keys, which exist only once the page's answer was checked. What
//! arrives goes to the session loop as the events of WebRTC do (`RtcEvent`): the rules are there.
//!
//! Nothing here waits for the network but the task of the connection. What is to be sent stands in
//! a `Queue`, which has an end, and pictures are made on a thread of their own.

use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, Weak},
    time::{Duration, Instant},
};

use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use libwebrtc::prelude::*;
use remvanta_protocol::tunnel::{Keys, MAX_CONTENT};
use serde::{Deserialize, Serialize};
use tokio::{
    net::{TcpSocket, TcpStream},
    sync::{Notify, OwnedSemaphorePermit, Semaphore, oneshot},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{self, Message, client::IntoClientRequest, protocol::WebSocketConfig},
};
use uuid::Uuid;

use crate::{
    audio::SoundSink,
    capture::PictureSink,
    clipboard,
    encode::{Encoded, Encoder},
    files::Wire,
    pace::{Flow, Pace},
    rtc::RtcEvent,
    sound_out::{Numbers, Packets},
    window::{PIECE, Window},
};

#[cfg(test)]
#[path = "tunnel_tests.rs"]
mod tests;

/// What a frame carries.
pub const CONTROL: u8 = 1;
pub const CLIPBOARD: u8 = 2;
pub const FILE_TEXT: u8 = 3;
pub const FILE_BYTES: u8 = 4;
pub const PICTURE: u8 = 5;
pub const SOUND: u8 = 6;

/// What the server takes in one message.
const LARGEST_MESSAGE: usize = 40 * 1024;
/// The code with which the server closes the tunnel of a session that has ended.
const SESSION_ENDED: u16 = 4002;

/// How much may stand in the system's own buffer: what is in there goes before everything else.
/// The files are held back sooner, by their `Window`.
const IN_SOCKET: u32 = 256 * 1024;
/// How long one of the server's addresses may take to answer before the next one is tried.
const PER_ADDRESS: Duration = Duration::from_secs(3);
/// How long the connection may take nothing at all.
const STALLED: Duration = Duration::from_secs(10);
/// How long the server may say nothing. It sends a ping after 15 seconds without a frame.
const SILENT: Duration = Duration::from_secs(25);
/// How much of what arrived may wait for the session loop. Then no more is read.
const UNHEARD: usize = 4 << 20;
/// What the shortest frame counts for, as it costs more than its own bytes.
const LEAST_ROOM: u32 = 256;
/// How long the session loop may keep all of that room. A slow disk can hold it up for more than ten
/// seconds when a file is complete.
const DEAF: Duration = Duration::from_secs(30);
/// The shortest piece that is not the last of its message. So a message has a few hundred at most, and
/// one that is not complete never holds much of the room that only its end gives back.
const LEAST_PIECE: usize = 1024;

/// The longest message of each kind that an honest page sends.
const LONGEST_FILE_TEXT: usize = 64 * 1024;
const LONGEST_FILE_BYTES: usize = 40_000;

/// The page is told how much of its files was read after so many bytes, or after this time.
const TOLD_AFTER: u64 = 8 << 10;
const TOLD_WITHIN: Duration = Duration::from_millis(100);

/// The two ways a session's data can go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Path {
    Tunnel,
    Rtc,
}

/// Why a tunnel is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    /// It broke. The next one may work.
    Cut,
    /// The server says that the session is over.
    Ended,
    /// This server has no tunnel for this session, and will not have one.
    Never,
}

/// Keeps a place for what arrived until the session loop is done with it.
pub type Room = OwnedSemaphorePermit;
pub type Emit = Arc<dyn Fn(RtcEvent, Option<Room>) + Send + Sync>;

/// One connection. Dropping it ends it at once: what still waits is not sent.
pub struct Tunnel {
    queue: Arc<Queue>,
    keys: Option<oneshot::Sender<Keys>>,
    task: tokio::task::AbortHandle,
    studio: Option<Arc<Studio>>,
    /// When the last frame of the page was read.
    heard: Arc<Mutex<Instant>>,
}

impl Tunnel {
    /// Opens this side of tunnel `n` of a session. `server` is the server's address, and `token`
    /// this device's. It waits for `open`.
    pub fn start(server: &str, token: &str, session: Uuid, n: u32, emit: Emit) -> Tunnel {
        let queue = Arc::new(Queue::default());
        let (keys, given) = oneshot::channel();
        let (address, token, line) =
            (crate::runtime::socket_address(server, &format!("/tunnel?session={session}&n={n}")), token.to_owned(), queue.clone());
        let heard = Arc::new(Mutex::new(Instant::now()));
        let hears = heard.clone();
        let task = tokio::spawn(async move {
            let gone = match address.map_err(|_| Gone::Never) {
                Ok(address) => match dial(&address, &token).await {
                    Ok(socket) => carry(socket, &line, given, &emit, &hears).await,
                    Err(gone) => gone,
                },
                Err(gone) => gone,
            };
            line.end();
            emit(RtcEvent::TunnelGone(gone), None);
        });
        Tunnel { queue, keys: Some(keys), task: task.abort_handle(), studio: None, heard }
    }

    /// The page's answer passed every check: from now on frames go both ways.
    pub fn open(&mut self, keys: Keys) {
        if let Some(give) = self.keys.take() {
            let _ = give.send(keys);
        }
    }

    /// Sends one message, in pieces when it is long. False when the tunnel is over.
    pub fn send(&self, kind: u8, message: &[u8]) -> bool {
        self.queue.message(kind, message)
    }

    /// The files' way over this tunnel, as the file transfer code sees it.
    pub fn files_wire(&self) -> Arc<dyn Wire> {
        self.queue.clone()
    }

    /// Pictures are wanted from now on, beginning with a whole one. Gives where they go.
    pub fn pictures(&mut self) -> Option<Box<dyn PictureSink>> {
        let studio = match &self.studio {
            Some(studio) => studio.clone(),
            None => {
                let studio = Arc::new(Studio::new());
                let (works, queue) = (studio.clone(), self.queue.clone());
                let thread = std::thread::Builder::new().name("remvanta-encoder".into()).spawn(move || works.run(&queue));
                if let Err(error) = thread {
                    log!("tunnel: no pictures, the encoder's thread did not start: {error}");
                    return None;
                }
                self.studio = Some(studio.clone());
                studio
            }
        };
        studio.change(|desk| (desk.on, desk.begins) = (true, true));
        Some(Box::new(Taker(studio)))
    }

    /// No more pictures. One that is being encoded still goes.
    pub fn no_pictures(&self) {
        if let Some(studio) = &self.studio {
            studio.change(|desk| (desk.on, desk.newest) = (false, None));
        }
    }

    /// Where the computer's sound goes from now on. Its numbers go on from what was sent here before.
    pub fn sound(&self) -> Option<SoundSink> {
        let (queue, mut packets) = match Packets::new() {
            Ok(packets) => (self.queue.clone(), packets),
            Err(error) => {
                log!("tunnel: no sound: {error:#}");
                return None;
            }
        };
        // As long as this sink is there, the pictures make room for the sound.
        let wanted = Arc::new(());
        self.queue.waiting().sound_wanted = Arc::downgrade(&wanted);
        Some(Box::new(move |piece| {
            let _ = &wanted;
            let packet = packets.take(piece, &mut queue.numbers.lock().unwrap_or_else(|broken| broken.into_inner()), Instant::now());
            if let Some(packet) = packet {
                queue.sound(packet, Instant::now());
            }
        }))
    }

    /// For how long nothing of the page was read.
    pub fn silent(&self) -> Duration {
        self.heard.lock().map(|heard| heard.elapsed()).unwrap_or_default()
    }

    /// The page has read so many bytes of files on this tunnel, the newest `at` this time of its clock.
    pub fn read(&self, bytes: u64, at: u64) {
        self.queue.waiting().window.read(bytes, at, Instant::now());
        self.queue.more.notify_one();
    }

    /// The page showed picture `n`.
    pub fn acked(&self, n: u32) {
        if let Some(studio) = &self.studio {
            studio.pace().acked(n, Instant::now());
        }
    }

    /// The page asks for a whole picture. The last one that came to it is `n`.
    pub fn key(&self, n: u32) {
        if let Some(studio) = &self.studio {
            studio.pace().whole_wanted(n, Instant::now());
        }
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.queue.end();
        self.task.abort();
        if let Some(studio) = &self.studio {
            studio.change(|desk| (desk.over, desk.newest) = (true, None));
        }
    }
}

// ------------------------------------------------------------------ what waits to be sent

/// The order in which waiting frames go: control, sound, clipboard, picture, files.
fn rank(kind: u8) -> usize {
    match kind {
        CONTROL => 0,
        SOUND => 1,
        CLIPBOARD => 2,
        PICTURE => 3,
        _ => 4,
    }
}

/// How many bytes of each may wait. An honest page takes what it asked for, and never lets so much
/// come together: files wait at 1 MB, and pictures for the page's word after a few. Sound never comes
/// near it, as it does not wait for long.
const MOST_WAITING: [usize; 5] = [256 << 10, 256 << 10, 1 << 20, 16 << 20, 4 << 20];
/// Sound that waited longer than this is not sent any more. Nobody wants to hear it late.
const SOUND_WAITS: Duration = Duration::from_millis(200);

/// The frames that wait, not sealed yet: that happens in the order they go.
#[derive(Default)]
struct Queue {
    waiting: Mutex<Waiting>,
    more: Notify,
    /// Counts the packets of sound. Apart from what waits, so that nothing waits for the sound's encoder.
    numbers: Mutex<Numbers>,
}

#[derive(Default)]
struct Waiting {
    lines: [VecDeque<(u8, Vec<u8>)>; 5],
    bytes: [usize; 5],
    /// When each packet of sound that waits was made.
    made: VecDeque<Instant>,
    /// What the files may have on the way.
    window: Window,
    /// Alive as long as the sound goes this way.
    sound_wanted: Weak<()>,
    /// Holds the pictures back beside sound. None before the first one.
    flow: Option<Flow>,
    over: bool,
}

/// What `Waiting::pop` gives.
enum Next {
    Frame((u8, Vec<u8>)),
    /// A picture is held back for so long, unless something else comes.
    Later(Duration),
    Nothing,
}

impl Waiting {
    /// The next frame to go, if one may.
    fn pop(&mut self, now: Instant) -> Next {
        self.drop_old_sound(now);
        let Some(rank) = self.lines.iter().position(|line| !line.is_empty()) else { return Next::Nothing };
        let files = rank == self::rank(FILE_BYTES);
        let length = self.lines[rank][0].1.len();
        // They come last, so nothing else waits behind them.
        if files && !self.window.room(length) {
            return Next::Nothing;
        }
        if rank == self::rank(PICTURE)
            && self.sound_wanted.strong_count() > 0
            && let Some(flow) = &mut self.flow
        {
            // The files wait too: the line is full.
            let wait = flow.wait(now);
            if !wait.is_zero() {
                return Next::Later(wait);
            }
            flow.sent(length, now);
        }
        self.bytes[rank] -= length;
        if files {
            self.window.sent(length, now);
        }
        if rank == self::rank(SOUND) {
            self.made.pop_front();
        }
        self.lines[rank].pop_front().map_or(Next::Nothing, Next::Frame)
    }

    fn drop_old_sound(&mut self, now: Instant) {
        let sound = rank(SOUND);
        while self.made.front().is_some_and(|made| now.saturating_duration_since(*made) > SOUND_WAITS) {
            self.made.pop_front();
            self.bytes[sound] -= self.lines[sound].pop_front().map_or(0, |(_, packet)| packet.len());
        }
    }
}

impl Queue {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    fn message(&self, kind: u8, message: &[u8]) -> bool {
        if kind == CONTROL {
            return self.push(kind, vec![message.to_vec()]);
        }
        let most = if rank(kind) == rank(FILE_BYTES) { PIECE } else { MAX_CONTENT };
        self.push(kind, pieces(message, most, |last| vec![u8::from(last)]))
    }

    fn picture(&self, n: u32, picture: &Encoded) -> bool {
        let head = |last| [&[u8::from(last) | u8::from(picture.whole) << 1][..], &n.to_be_bytes()].concat();
        // Short ones, as sound goes between them.
        self.push(PICTURE, pieces(&picture.data, PIECE, head))
    }

    /// Whether the pictures are held back for sound.
    fn sounds(&self) -> bool {
        self.waiting().sound_wanted.strong_count() > 0
    }

    /// How fast the pictures go beside sound (`Pace::flow`).
    fn flow(&self, kbps: f64, now: Instant) {
        self.waiting().flow.get_or_insert_with(|| Flow::new(kbps, now)).set(kbps, now);
    }

    /// One packet of sound. What waited too long makes room for it, so sound never ends the tunnel.
    fn sound(&self, packet: Vec<u8>, now: Instant) {
        let mut waiting = self.waiting();
        waiting.drop_old_sound(now);
        if !waiting.over {
            waiting.made.push_back(now);
            waiting.bytes[rank(SOUND)] += packet.len();
            waiting.lines[rank(SOUND)].push_back((SOUND, packet));
            self.more.notify_one();
        }
    }

    /// All of them or none. When too much waits, the tunnel is over: a missing piece could not be told.
    fn push(&self, kind: u8, frames: Vec<Vec<u8>>) -> bool {
        let mut waiting = self.waiting();
        if waiting.over {
            return false;
        }
        let (rank, bytes) = (rank(kind), frames.iter().map(Vec::len).sum::<usize>());
        waiting.bytes[rank] += bytes;
        if waiting.bytes[rank] > MOST_WAITING[rank] {
            drop(waiting);
            log!("tunnel: the page does not take what is sent to it");
            self.end();
            return false;
        }
        waiting.lines[rank].extend(frames.into_iter().map(|frame| (kind, frame)));
        self.more.notify_one();
        true
    }

    /// The next frame to go. None when the tunnel is over.
    async fn next(&self) -> Option<(u8, Vec<u8>)> {
        loop {
            let next = {
                let mut waiting = self.waiting();
                if waiting.over {
                    return None;
                }
                waiting.pop(Instant::now())
            };
            match next {
                Next::Frame(frame) => return Some(frame),
                Next::Nothing => self.more.notified().await,
                Next::Later(wait) => {
                    let _ = tokio::time::timeout(wait, self.more.notified()).await;
                }
            }
        }
    }

    fn end(&self) {
        *self.waiting() = Waiting { over: true, ..Waiting::default() };
        self.more.notify_one();
    }
}

/// Cuts a message so that each piece has at most so many bytes together with its head.
fn pieces(message: &[u8], most: usize, head: impl Fn(bool) -> Vec<u8>) -> Vec<Vec<u8>> {
    let most = most - head(false).len();
    let count = message.len().div_ceil(most).max(1);
    (0..count)
        .map(|at| {
            let mut frame = head(at + 1 == count);
            frame.extend_from_slice(&message[at * most..message.len().min((at + 1) * most)]);
            frame
        })
        .collect()
}

impl Wire for Queue {
    fn send(&self, data: &[u8], binary: bool) -> bool {
        self.message(if binary { FILE_BYTES } else { FILE_TEXT }, data)
    }

    fn buffered(&self) -> u64 {
        self.waiting().bytes[rank(FILE_BYTES)] as u64
    }
}

// ------------------------------------------------------------------ the connection

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn dial(address: &str, token: &str) -> Result<Socket, Gone> {
    let failed = |what: &str| {
        log!("tunnel: {what}");
        Gone::Cut
    };
    let mut request = address.into_client_request().map_err(|_| Gone::Never)?;
    request.headers_mut().insert("Authorization", format!("Bearer {token}").parse().map_err(|_| Gone::Never)?);
    request.headers_mut().insert("Sec-WebSocket-Protocol", "remvanta.tunnel.v1".parse().map_err(|_| Gone::Never)?);
    let secure = crate::runtime::secure_socket(address);
    // The same certificates as for the signaling socket.
    let trust = if secure { Some(crate::runtime::system_trust().map_err(|e| failed(&format!("{e:#}")))?) } else { None };
    let host = request.uri().host().unwrap_or_default().trim_matches(['[', ']']).to_owned();
    let port = request.uri().port_u16().unwrap_or(if secure { 443 } else { 80 });
    let stream = connect(&host, port).await.map_err(|e| failed(&format!("the server was not reached: {e}")))?;
    let config = WebSocketConfig::default().max_message_size(Some(LARGEST_MESSAGE)).max_frame_size(Some(LARGEST_MESSAGE));
    match tokio_tungstenite::client_async_tls_with_config(request, stream, Some(config), trust).await {
        Ok((socket, _)) => Ok(socket),
        Err(tungstenite::Error::Http(answer)) => {
            let status = answer.status().as_u16();
            log!("tunnel: the server answered {status}");
            // A server from before the tunnel answers with its web page.
            Err(if matches!(status, 401 | 408 | 429 | 500..) { Gone::Cut } else { Gone::Never })
        }
        Err(error) => Err(failed(&format!("no connection: {error}"))),
    }
}

/// As the library connects, but with a small buffer for what is sent, and without waiting for more.
async fn connect(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut last = std::io::ErrorKind::NotFound.into();
    for address in tokio::net::lookup_host((host, port)).await? {
        let socket = if address.is_ipv4() { TcpSocket::new_v4() } else { TcpSocket::new_v6() }?;
        let _ = socket.set_send_buffer_size(IN_SOCKET);
        match tokio::time::timeout(PER_ADDRESS, socket.connect(address)).await {
            Ok(Ok(stream)) => {
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Ok(Err(error)) => last = error,
            Err(_) => last = std::io::ErrorKind::TimedOut.into(),
        }
    }
    Err(last)
}

type Received = Option<Result<Message, tungstenite::Error>>;

/// What it means when something else than a frame came.
fn over(message: Received) -> Gone {
    match message {
        Some(Ok(Message::Close(Some(close)))) if u16::from(close.code) == SESSION_ENDED => Gone::Ended,
        _ => Gone::Cut,
    }
}

/// Passes frames both ways until the connection is over.
async fn carry(socket: Socket, queue: &Queue, mut given: oneshot::Receiver<Keys>, emit: &Emit, heard: &Mutex<Instant>) -> Gone {
    let (mut write, mut read) = socket.split();
    // The page's first frame can be faster than its answer. It is kept, and no other is read.
    let mut early = None;
    let Keys { mut send, mut receive } = loop {
        tokio::select! {
            keys = &mut given => match keys {
                Ok(keys) => break keys,
                Err(_) => return Gone::Cut,
            },
            message = read.next(), if early.is_none() => match message {
                Some(Ok(Message::Binary(frame))) => early = Some(frame),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                other => return over(other),
            },
        }
    };
    let reads = async {
        let (rooms, mut parts, mut files) = (Arc::new(Semaphore::new(UNHEARD)), Parts::default(), FilesRead::new());
        loop {
            let frame = match early.take() {
                Some(frame) => frame,
                None => match files.meanwhile(queue, tokio::time::timeout(SILENT, read.next())).await {
                    Ok(Some(Ok(Message::Binary(frame)))) => frame,
                    Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
                    Ok(other) => return over(other),
                    Err(_) => return Gone::Cut,
                },
            };
            // Before it is kept anywhere, as a piece too. All that is kept has its room.
            let size = (frame.len() as u32).max(LEAST_ROOM);
            let Ok(Ok(room)) = tokio::time::timeout(DEAF, rooms.clone().acquire_many_owned(size)).await else {
                log!("tunnel: ended, what arrived was not dealt with in time");
                return Gone::Cut;
            };
            let event = receive.open(&frame).map_err(|e| e.to_string()).and_then(|(kind, data)| {
                files.count(kind, data.len(), queue);
                parts.take(kind, data, room)
            });
            match event {
                Ok(event) => {
                    if let Ok(mut heard) = heard.lock() {
                        *heard = Instant::now();
                    }
                    if let Some((event, room)) = event {
                        emit(event, Some(room));
                    }
                }
                Err(why) => {
                    log!("tunnel: ended, {why}");
                    return Gone::Cut;
                }
            }
        }
    };
    let writes = async {
        while let Some((kind, content)) = queue.next().await {
            let Ok(frame) = send.seal(kind, &content) else { return };
            if !matches!(tokio::time::timeout(STALLED, write.send(Message::binary(frame))).await, Ok(Ok(()))) {
                return;
            }
        }
    };
    tokio::select! {
        gone = reads => gone,
        () = writes => Gone::Cut,
    }
}

/// Tells the page how much of its files was read, so that it sends no more than the line takes.
struct FilesRead {
    /// The clock that is told: ms since the tunnel began. Only how it changes counts.
    began: Instant,
    /// When the newest bytes were read.
    at: Instant,
    bytes: u64,
    told: u64,
    /// When the oldest bytes were read that the page was not told about.
    since: Option<tokio::time::Instant>,
}

impl FilesRead {
    fn new() -> FilesRead {
        let now = Instant::now();
        FilesRead { began: now, at: now, bytes: 0, told: 0, since: None }
    }

    fn count(&mut self, kind: u8, bytes: usize, queue: &Queue) {
        if !matches!(kind, FILE_TEXT | FILE_BYTES) {
            return;
        }
        self.bytes += bytes as u64;
        self.at = Instant::now();
        self.since.get_or_insert_with(tokio::time::Instant::now);
        if self.bytes - self.told >= TOLD_AFTER {
            self.tell(queue);
        }
    }

    fn tell(&mut self, queue: &Queue) {
        (self.told, self.since) = (self.bytes, None);
        let at = self.at.duration_since(self.began).as_millis();
        queue.message(CONTROL, format!(r#"{{"t":"read","bytes":{},"at":{at}}}"#, self.bytes).as_bytes());
    }

    /// Waits for something else, and tells in time.
    async fn meanwhile<T>(&mut self, queue: &Queue, other: impl Future<Output = T>) -> T {
        tokio::pin!(other);
        if let Some(since) = self.since {
            tokio::select! {
                done = &mut other => return done,
                () = tokio::time::sleep_until(since + TOLD_WITHIN) => self.tell(queue),
            }
        }
        other.await
    }
}

/// A message that comes in pieces, with the room of all that came of it.
#[derive(Default)]
struct Part {
    data: Vec<u8>,
    room: Option<Room>,
}

/// Puts the messages together that came in pieces.
#[derive(Default)]
struct Parts {
    clipboard: Part,
    text: Part,
    bytes: Part,
}

impl Parts {
    /// What a frame completes. An error is something no honest page sends.
    fn take(&mut self, kind: u8, data: Vec<u8>, room: Room) -> Result<Option<(RtcEvent, Room)>, String> {
        let (part, most) = match kind {
            CONTROL => return Ok(Some((RtcEvent::Message(data), room))),
            CLIPBOARD => (&mut self.clipboard, clipboard::MAX_MESSAGE),
            FILE_TEXT => (&mut self.text, LONGEST_FILE_TEXT),
            FILE_BYTES => (&mut self.bytes, LONGEST_FILE_BYTES),
            // Pictures and sound only go the other way.
            _ => return Ok(None),
        };
        let last = match data[..] {
            [1, ..] => true,
            [0, ..] if data.len() >= LEAST_PIECE => false,
            _ => return Err("a piece without a head, or one that is too short".into()),
        };
        if part.data.len() + data.len() - 1 > most {
            return Err("a message without an end".into());
        }
        part.data.extend_from_slice(&data[1..]);
        let mut all = room;
        if let Some(before) = part.room.take() {
            all.merge(before);
        }
        if !last {
            part.room = Some(all);
            return Ok(None);
        }
        let whole = std::mem::take(&mut part.data);
        let event = if kind == CLIPBOARD { RtcEvent::Clipboard(whole) } else { RtcEvent::Files(whole, kind == FILE_BYTES) };
        Ok(Some((event, all)))
    }
}

// ------------------------------------------------------------------ the picture

/// How often `Pace` is asked on a still screen. A little more than the time between two pictures,
/// so that a screen that moves asks only once for each.
const ASKED_EVERY: Duration = Duration::from_millis(36);
/// How long the encoder rests after it failed.
const RESTS: Duration = Duration::from_secs(1);

/// Where one tunnel's pictures are encoded: on a thread of its own, so that neither the capture nor
/// the session loop waits for it. Only the newest picture waits for the encoder.
struct Studio {
    desk: Mutex<Desk>,
    changed: Condvar,
    pace: Mutex<Pace>,
}

#[derive(Default)]
struct Desk {
    newest: Option<I420Buffer>,
    /// The pictures go this way now.
    on: bool,
    /// They begin to: with a whole one, and with nothing from before.
    begins: bool,
    over: bool,
}

impl Desk {
    fn wanted(&self) -> bool {
        self.on && !self.over
    }
}

/// Hands the capture's pictures to a studio.
struct Taker(Arc<Studio>);

impl PictureSink for Taker {
    fn picture(&self, picture: &VideoFrame<I420Buffer>) {
        if !self.0.desk().wanted() {
            return;
        }
        let copy = copy(&picture.buffer);
        self.0.change(|desk| {
            if desk.wanted() {
                desk.newest = Some(copy);
            }
        });
    }
}

impl Studio {
    fn new() -> Studio {
        Studio { desk: Mutex::default(), changed: Condvar::new(), pace: Mutex::new(Pace::new(Instant::now())) }
    }

    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    fn pace(&self) -> MutexGuard<'_, Pace> {
        self.pace.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    fn change(&self, change: impl FnOnce(&mut Desk)) {
        change(&mut self.desk());
        self.changed.notify_one();
    }

    /// Waits for the next picture, but only a moment, and as long as pictures are not wanted. Gives it,
    /// and whether they begin now. None: it is over.
    fn wait(&self) -> Option<(Option<I420Buffer>, bool)> {
        let mut desk = self.changed.wait_while(self.desk(), |desk| !desk.on && !desk.over).unwrap_or_else(|broken| broken.into_inner());
        if !desk.over && !desk.begins && desk.newest.is_none() {
            desk = self
                .changed
                .wait_timeout_while(desk, ASKED_EVERY, |desk| desk.wanted() && desk.newest.is_none())
                .unwrap_or_else(|broken| broken.into_inner())
                .0;
        }
        (!desk.over).then(|| (desk.newest.take(), std::mem::take(&mut desk.begins)))
    }

    fn run(&self, queue: &Queue) {
        // The screen as it was last seen, whether that was sent yet, and how wide.
        let (mut screen, mut unsent, mut sent_width) = (None::<I420Buffer>, false, 0);
        let mut encoder: Option<((u32, u32), Encoder)> = None;
        let (mut n, mut rests_until, mut failed) = (0, None::<Instant>, false);
        while let Some((newest, begins)) = self.wait() {
            if begins {
                (screen, unsent, encoder) = (None, false, None);
                // The page threw away what came while it looked elsewhere.
                self.pace().whole_wanted(n, Instant::now());
            }
            // Some systems give a picture 30 times a second whether something changed or not.
            if let Some(newest) = newest
                && !screen.as_ref().is_some_and(|old| same(old, &newest))
            {
                (screen, unsent) = (Some(newest), true);
            }
            let now = Instant::now();
            let (may, widest, whole, kbps, flow) = {
                let sounds = queue.sounds();
                let mut pace = self.pace();
                pace.beside_sound(sounds);
                (pace.may_encode(now), pace.max_width(), pace.whole(), pace.kbps(), pace.flow())
            };
            queue.flow(flow, now);
            let Some(picture) = &mut screen else { continue };
            let Some(size) = fit((picture.width(), picture.height()), widest) else { continue };
            if !may || !worth(unsent, whole, size.0, sent_width) || rests_until.is_some_and(|until| now < until) {
                continue;
            }
            let scaled = (size != (picture.width() & !1, picture.height() & !1)).then(|| picture.scale(size.0 as i32, size.1 as i32));
            let picture = scaled.as_ref().unwrap_or(picture);
            let encoded = encode(&mut encoder, picture, whole, kbps, now);
            match encoded {
                Ok(Some(encoded)) => {
                    n += 1;
                    (unsent, sent_width, failed) = (false, size.0, false);
                    // Before it can be on the way, so that no answer comes too early.
                    self.pace().sent(n, encoded.data.len(), size.0, encoded.whole, Instant::now());
                    queue.picture(n, &encoded);
                }
                Ok(None) => {}
                Err(error) => {
                    if !std::mem::replace(&mut failed, true) {
                        log!("tunnel: {error:#}");
                    }
                    (encoder, rests_until) = (None, Some(now + RESTS));
                }
            }
        }
    }
}

/// Whether the newest picture goes out when one may. Of a still screen only what was asked for does, and
/// what went out narrower than it may be now: its text is blurred.
fn worth(unsent: bool, whole: bool, width: u32, sent_width: u32) -> bool {
    unsent || whole || width > sent_width
}

/// Encodes one picture, with a new encoder when its size is another one.
fn encode(
    encoder: &mut Option<((u32, u32), Encoder)>,
    picture: &I420Buffer,
    whole: bool,
    kbps: u32,
    now: Instant,
) -> Result<Option<Encoded>> {
    let size = (picture.width(), picture.height());
    if encoder.as_ref().is_none_or(|(made_for, _)| *made_for != size) {
        *encoder = Some((size, Encoder::new(size.0, size.1)?));
    }
    let (_, encoder) = encoder.as_mut().expect("just made");
    encoder.set_kbps(kbps);
    encoder.encode(picture, whole, now)
}

/// The size in which a screen goes out: never larger than it is, at most this wide, and what the
/// encoder can do. None for one that is too small.
fn fit((width, height): (u32, u32), widest: u32) -> Option<(u32, u32)> {
    if width < 16 || height < 16 {
        return None;
    }
    // Only a very tall one is held back by its height.
    let wide = u64::from(width.min(widest)).min(u64::from(width) * 3840 / u64::from(height)).max(16);
    let high = u64::from(height) * wide / u64::from(width);
    Some((wide as u32 & !1, (high as u32).clamp(16, 3840) & !1))
}

fn planes(picture: &I420Buffer) -> [(&[u8], usize, usize); 3] {
    let ((y, u, v), (stride_y, stride_u, stride_v)) = (picture.data(), picture.strides());
    let (width, half) = (picture.width() as usize, picture.width().div_ceil(2) as usize);
    [(y, stride_y as usize, width), (u, stride_u as usize, half), (v, stride_v as usize, half)]
}

fn copy(picture: &I420Buffer) -> I420Buffer {
    let mut copy = I420Buffer::new(picture.width(), picture.height());
    let (stride_y, stride_u, stride_v) = copy.strides();
    let (y, u, v) = copy.data_mut();
    for ((from, stride, width), (to, to_stride)) in planes(picture).into_iter().zip([(y, stride_y), (u, stride_u), (v, stride_v)]) {
        for (from, to) in from.chunks(stride).zip(to.chunks_mut(to_stride as usize)) {
            to[..width].copy_from_slice(&from[..width]);
        }
    }
    copy
}

fn same(a: &I420Buffer, b: &I420Buffer) -> bool {
    (a.width(), a.height()) == (b.width(), b.height())
        && planes(a)
            .into_iter()
            .zip(planes(b))
            .all(|((a, stride, width), (b, other, _))| a.chunks(stride).zip(b.chunks(other)).all(|(a, b)| a[..width] == b[..width]))
}
