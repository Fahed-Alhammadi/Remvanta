//! The two paths of a session on the computer that is used: the tunnel through the server, and
//! WebRTC. The page chooses which one is used and numbers its moves. This side offers the tunnels,
//! feeds the path that is used, and lets nothing count that was stuck on the other one. What each
//! message may do is in `runtime.rs`, the same for both paths. See `contracts/control.md`.

use remvanta_protocol::tunnel::{TunnelBinding, TunnelCheck, TunnelKey};

use super::*;
use crate::tunnel::{self, CLIPBOARD, CONTROL, Gone, Path, Room, Tunnel};

#[cfg(test)]
#[path = "paths_tests.rs"]
mod tests;

/// How long a tunnel waits for the page's first word. Then it is given up for a new one.
const ALONE: Duration = Duration::from_secs(10);
/// The waits before a new tunnel after the first, second, ... that broke. The last one stays.
const WAITS: [Duration; 4] = [Duration::ZERO, Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(5)];
/// A tunnel that worked for so long was a good one: the waits begin again.
const GOOD: Duration = Duration::from_secs(10);
/// With neither path for so long, the session is over.
const PATHLESS: Duration = Duration::from_secs(30);
/// How long something may be held down through the tunnel while nothing is read from it. The page
/// says every second that it still holds it.
const UNHEARD: Duration = Duration::from_secs(4);
/// How many moves the page may make at once, and in a second after that.
const MOVES: (f64, f64) = (10.0, 2.0);
/// So many moves of a session are written to the log. The page can make some every second for hours.
const LOGGED_MOVES: u32 = 50;
/// The server and the app are told how the session goes once in this time, at most.
const TOLD_EVERY: Duration = Duration::from_secs(1);
/// How long a clipboard message waits for the news of a move that it overtook.
const HELD: Duration = Duration::from_secs(1);

/// By which connection something came. Each tunnel is another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    Rtc,
    Tunnel(u32),
}

/// What the page says about the paths and the pictures.
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Word {
    /// Move `m` goes to this path.
    Path { to: Path, m: u64 },
    /// Picture `n` was shown.
    Ack { n: u32 },
    /// Send a whole picture. `n` is the last one that arrived, 0 for none.
    Key { n: u32 },
    /// The page can play the sound that comes on this tunnel, and wants it.
    Sound {},
    /// It turned out that it cannot: no more sound on this tunnel.
    Soundless {},
    /// Something is still held down. That it came is all that counts.
    Held {},
    /// So many bytes of files were read on this tunnel, the newest at this time of the page's clock.
    Read { bytes: u64, at: u64 },
}

/// How many of something may still come: so many at once, and so many a second after that.
pub(super) struct Allowance {
    most: f64,
    a_second: f64,
    left: f64,
    at: Instant,
}

impl Allowance {
    pub fn new((most, a_second): (f64, f64)) -> Allowance {
        Allowance { most, a_second, left: most, at: Instant::now() }
    }

    pub fn take(&mut self, now: Instant) -> bool {
        let more = now.saturating_duration_since(self.at).as_secs_f64() * self.a_second;
        self.left = (self.left + more).min(self.most);
        self.at = now;
        let may = self.left >= 1.0;
        if may {
            self.left -= 1.0;
        }
        may
    }
}

/// The page's moves, over all tunnels of the session.
pub(super) struct Moves {
    pub path: Path,
    /// The highest number that was heard. 0: none yet.
    newest: u64,
    /// The number that was heard last on WebRTC.
    on_rtc: u64,
}

impl Default for Moves {
    fn default() -> Self {
        Moves { path: Path::Tunnel, newest: 0, on_rtc: 0 }
    }
}

impl Moves {
    /// The page named its path. True when it is another one than before. The number is kept in any case.
    fn heard(&mut self, way: Way, to: Path, m: u64) -> bool {
        if way == Way::Rtc {
            // A move to the tunnel is only ever said on the tunnel.
            if to != Path::Rtc {
                return false;
            }
            self.on_rtc = m;
        }
        if m <= self.newest {
            return false;
        }
        self.newest = m;
        std::mem::replace(&mut self.path, to) != to
    }

    /// Whether input that came this way counts. What was stuck in WebRTC while the page was on the
    /// tunnel comes before the word of the move back, and does not.
    fn applies(&self, way: Way) -> bool {
        self.newest > 0
            && match way {
                Way::Rtc => self.path == Path::Rtc && self.on_rtc == self.newest,
                Way::Tunnel(_) => self.path == Path::Tunnel,
            }
    }
}

/// What a session with a page that knows the tunnel has beside WebRTC.
pub(super) struct Paths {
    /// The number of the last offer.
    pub n: u32,
    /// The key of that offer, until its answer came.
    key: Option<TunnelKey>,
    pub tunnel: Option<Tunnel>,
    /// The page's first word came on this tunnel.
    pub up: bool,
    /// The page asked for the sound on this tunnel, since the last move.
    sound: bool,
    /// It said that it cannot play it. What it asks on this tunnel after that does not count.
    soundless: bool,
    /// When the last offer was made, and when its tunnel came up.
    offered: Instant,
    since: Instant,
    /// How many tunnels broke, one after the other.
    broken: usize,
    /// When the next offer is due.
    next: Option<Instant>,
    /// This server has no tunnel.
    never: bool,
    pub moves: Moves,
    /// Since when neither path works.
    pathless: Option<Instant>,
    /// What this computer would open a channel for in a WebRTC session, as it was said on this tunnel.
    files: bool,
    /// A clipboard message that came by WebRTC before the word of the move there, and its number.
    held: Option<(u64, Vec<u8>)>,
    held_count: u64,
    /// The moves that may still come on the tunnel, and on WebRTC.
    tunnel_moves: Allowance,
    rtc_moves: Allowance,
    /// How many moves were written down.
    logged_moves: u32,
    /// It was written down that an old answer came. The page can send many.
    old_answer: bool,
    /// The files gave up WebRTC, and the tunnels up to this number.
    left_rtc: bool,
    left_n: u32,
}

impl Paths {
    fn new() -> Paths {
        let now = Instant::now();
        Paths {
            n: 0,
            key: None,
            tunnel: None,
            up: false,
            sound: false,
            soundless: false,
            offered: now,
            since: now,
            broken: 0,
            next: None,
            never: false,
            moves: Moves::default(),
            pathless: Some(now),
            files: false,
            held: None,
            held_count: 0,
            tunnel_moves: Allowance::new(MOVES),
            rtc_moves: Allowance::new(MOVES),
            logged_moves: 0,
            old_answer: false,
            left_rtc: false,
            left_n: 0,
        }
    }
}

impl Live {
    pub fn may(&self, capability: &str) -> bool {
        self.grant.capabilities.iter().any(|c| c == capability)
    }

    /// Whether input and clipboard messages that came this way count now. Of a WebRTC that is down
    /// nothing does: nobody would let go of what it presses.
    pub fn applies(&self, way: Way) -> bool {
        (way != Way::Rtc || self.rtc_up) && self.paths.as_ref().is_none_or(|paths| paths.moves.applies(way))
    }

    /// The tunnel, when the pictures and the answers go through it now.
    fn tunnel_in_use(&self) -> Option<&Tunnel> {
        self.paths.as_ref().filter(|paths| paths.up && paths.moves.path == Path::Tunnel)?.tunnel.as_ref()
    }

    /// Where the computer's sound has to go now: only by the path in use, and by the tunnel only when the
    /// page asked for it there. None: nothing is to be recorded.
    fn sound_way(&self) -> Option<Way> {
        if self.no_sound || self.role != "host" || !self.may("audio") {
            return None;
        }
        match &self.paths {
            Some(paths) if paths.moves.path == Path::Tunnel => (paths.up && paths.sound).then_some(Way::Tunnel(paths.n)),
            Some(_) => self.rtc_up.then_some(Way::Rtc),
            // Without a tunnel it goes on while WebRTC is interrupted.
            None => (self.rtc.is_some() && (self.rtc_up || self.sound.is_some())).then_some(Way::Rtc),
        }
    }

    /// Records the sound, or stops to, as `sound_way` says. One recording goes on over a move.
    fn settle_sound(&mut self, mode: AudioMode, on_start: impl Fn(bool) + Send + 'static) {
        let way = self.sound_way().filter(|_| mode != AudioMode::Off);
        if way == self.sound.as_ref().map(|(way, _)| *way) {
            return;
        }
        let sink = match way {
            Some(Way::Rtc) => self.rtc.as_ref().and_then(Peer::sound),
            Some(Way::Tunnel(_)) => self.paths.as_ref().and_then(|paths| paths.tunnel.as_ref()?.sound()),
            None => None,
        };
        self.sound = match (way.zip(sink), self.sound.take()) {
            (Some((way, sink)), Some((_, recording))) => {
                recording.send_to(sink);
                Some((way, recording))
            }
            (Some((way, sink)), None) => Some((way, Recording::start(mode, sink, on_start))),
            (None, _) => None,
        };
    }

    /// Answers on the path in use.
    pub fn say(&self, message: &str) {
        if let Some(tunnel) = self.tunnel_in_use() {
            tunnel.send(CONTROL, message.as_bytes());
        } else if let Some(rtc) = &self.rtc {
            rtc.send(false, message);
        }
    }

    /// Sends a clipboard message the way the question came.
    pub fn say_clipboard(&self, way: Way, message: &str) {
        if way == Way::Rtc {
            if let Some(rtc) = &self.rtc {
                rtc.send_clipboard(message);
            }
        } else if let Some(tunnel) = self.paths.as_ref().and_then(|paths| paths.tunnel.as_ref()) {
            tunnel.send(CLIPBOARD, message.as_bytes());
        }
    }

    /// Where the files of this session go: WebRTC, or the way the page chose. None: there is none yet, or
    /// files are not on there.
    pub fn files_wire(&self) -> Option<Arc<dyn files::Wire>> {
        match (&self.paths, self.files_way) {
            (None, _) | (_, Some(Way::Rtc)) => self.rtc.as_ref()?.files_wire(),
            (Some(paths), Some(Way::Tunnel(n))) if paths.n == n && paths.files => Some(paths.tunnel.as_ref()?.files_wire()),
            _ => None,
        }
    }

    /// This path broke. What is held down came by the one that is used: an idle one lets go of nothing.
    pub fn broke(&mut self, path: Path) {
        if self.paths.as_ref().is_none_or(|paths| paths.moves.path == path) {
            self.let_go();
        }
    }

    pub fn let_go(&mut self) {
        self.held_on_tunnel.clear();
        if let Some(sink) = self.sink.as_mut() {
            sink.release_all();
        }
    }
}

impl Core {
    /// The page said that it knows the tunnel: the session begins there.
    pub(super) fn begin_paths(&mut self, id: Uuid) {
        if let Some(s) = self.sessions.get_mut(&id) {
            s.paths = Some(Paths::new());
            self.offer_tunnel(id);
        }
    }

    /// Offers the next tunnel, with a new key, and opens this side of it.
    fn offer_tunnel(&mut self, id: Uuid) {
        let internal = self.internal.clone();
        let Some(s) = self.sessions.get_mut(&id) else { return };
        let (Some(paths), Some(token)) = (s.paths.as_mut(), self.device_token.as_ref()) else { return };
        paths.n += 1;
        let n = paths.n;
        (paths.next, paths.offered) = (None, Instant::now());
        let offer = || {
            let key = TunnelKey::generate()?;
            let message = TunnelBinding {
                role: Role::Offer,
                grant: &s.grant,
                signer_device_id: s.own.device_id,
                peer_device_id: s.peer.device_id,
                n,
                signer_key: key.public_key(),
                peer_key: &[],
                signer_nonce: s.own_nonce,
                peer_nonce: s.peer_nonce.ok_or_else(|| anyhow!("no nonce from the peer yet"))?,
            }
            .message();
            let signature = s.own.key.sign(&message)?;
            let binding = wire::Binding { v: 1, device_id: s.own.device_id, nonce: protocol::encode(&s.own_nonce), signature };
            let offer = wire::TunnelDescription { n, key: protocol::encode(key.public_key()), binding };
            anyhow::Ok((key, serde_json::to_value(offer)?))
        };
        let (key, offer) = match offer() {
            Ok(made) => made,
            Err(error) => {
                log!("session {id}: no tunnel could be offered: {error:#}");
                return self.tunnel_gone(id, Gone::Cut);
            }
        };
        let emit: tunnel::Emit = Arc::new(move |event, room| {
            let _ = internal.send(Internal::Path(id, Way::Tunnel(n), event, room));
        });
        (paths.key, paths.sound, paths.soundless) = (Some(key), false, false);
        // The offer first, as the page only comes after it.
        self.outbox.send(wire::Envelope::new("tunnel.offer", Some(id), offer));
        paths.tunnel = Some(Tunnel::start(&self.identity.server, token, id, n, emit));
    }

    /// The page's answer. Every check runs here, before the tunnel gets its keys.
    pub(super) fn tunnel_answer(&mut self, id: Uuid, answer: Value) {
        let (clipboard, files) = self.channels(id);
        let Some(s) = self.sessions.get_mut(&id) else { return };
        // Nobody was asked.
        let Some(paths) = s.paths.as_mut() else { return };
        let Ok(answer) = serde_json::from_value::<wire::TunnelDescription>(answer) else {
            return self.unverified(id, "unreadable tunnel answer");
        };
        if answer.n > paths.n {
            return self.unverified(id, "an answer to a tunnel that was not offered");
        }
        // Late, for a tunnel that was given up, or said twice. It opens nothing.
        let Some(key) = (if answer.n == paths.n { paths.key.take() } else { None }) else {
            if !std::mem::replace(&mut paths.old_answer, true) {
                log!("session {id}: an old answer to a tunnel was left out");
            }
            return;
        };
        let check = TunnelCheck {
            grant: &s.grant,
            role: Role::Answer,
            own_device_id: s.own.device_id,
            peer_device_id: s.peer.device_id,
            peer_public_key: &s.peer_key,
            own_nonce: s.own_nonce,
            // There was no offer without it.
            peer_nonce: s.peer_nonce.unwrap_or_default(),
            now: now_unix(),
            last_n: paths.n - 1,
        };
        let keys = match check.keys(&answer, key) {
            Ok(keys) => keys,
            Err(error) => return self.unverified(id, &error.to_string()),
        };
        paths.files = files;
        if let Some(tunnel) = paths.tunnel.as_mut() {
            tunnel.send(CONTROL, json!({"t": "can", "clipboard": clipboard, "files": files}).to_string().as_bytes());
            tunnel.open(keys);
        }
        self.proved(id);
    }

    /// Something came on one of the paths. `_room` is given back when it was dealt with.
    pub(super) async fn on_path(&mut self, id: Uuid, way: Way, event: RtcEvent, _room: Option<Room>) {
        if let Way::Tunnel(n) = way {
            let Some(paths) = self.sessions.get(&id).and_then(|s| s.paths.as_ref()) else { return };
            // From one that was given up meanwhile.
            if paths.n != n || paths.tunnel.is_none() {
                return;
            }
            let counts =
                paths.up || matches!(&event, RtcEvent::Message(data) if matches!(serde_json::from_slice(data), Ok(Word::Path { .. })));
            match event {
                RtcEvent::TunnelGone(gone) => return self.tunnel_gone(id, gone),
                // The page names its path before anything else.
                _ if !counts => return,
                _ => {}
            }
        }
        self.rtc(id, way, event).await;
    }

    /// The page's words about the paths and the pictures.
    pub(super) fn word(&mut self, id: Uuid, way: Way, word: Word) {
        let Some(s) = self.sessions.get_mut(&id) else { return };
        let Some(paths) = s.paths.as_mut() else { return };
        match (word, way) {
            (Word::Path { to, m }, _) => {
                let on_rtc = way == Way::Rtc;
                let allowance = if on_rtc { &mut paths.rtc_moves } else { &mut paths.tunnel_moves };
                if !allowance.take(Instant::now()) {
                    if !on_rtc {
                        log!("session {id}: the page moves without an end");
                        self.tunnel_gone(id, Gone::Cut);
                    }
                    return;
                }
                let moved = paths.moves.heard(way, to, m);
                if !on_rtc && !std::mem::replace(&mut paths.up, true) {
                    paths.since = Instant::now();
                }
                if moved {
                    // After a move back the page has to get ready to play it again, and asks then.
                    paths.sound = false;
                    let name = if to == Path::Tunnel { "the way through the server" } else { "WebRTC" };
                    paths.logged_moves = paths.logged_moves.saturating_add(1);
                    if paths.logged_moves <= LOGGED_MOVES {
                        log!("session {id}: the page uses {name}");
                    } else if paths.logged_moves == LOGGED_MOVES + 1 {
                        log!("session {id}: the page uses {name}; its next moves are not written down");
                    }
                    s.let_go();
                }
                self.settle(id);
                self.take_held(id);
            }
            // About the pictures it speaks only on the tunnel.
            (_, Way::Rtc) => {}
            (word, Way::Tunnel(_)) => match (word, &paths.tunnel) {
                (Word::Ack { n }, Some(tunnel)) => tunnel.acked(n),
                (Word::Key { n }, Some(tunnel)) => tunnel.key(n),
                (Word::Read { bytes, at }, Some(tunnel)) => tunnel.read(bytes, at),
                (Word::Sound {}, Some(_)) if !paths.sound && !paths.soundless => {
                    paths.sound = true;
                    self.settle(id);
                }
                (Word::Soundless {}, Some(_)) if !paths.soundless => {
                    (paths.sound, paths.soundless) = (false, true);
                    self.settle(id);
                }
                _ => {}
            },
        }
    }

    /// A tunnel is over. The session goes on, and another one is offered as long as that has a point.
    fn tunnel_gone(&mut self, id: Uuid, gone: Gone) {
        let Some(s) = self.sessions.get_mut(&id) else { return };
        s.broke(Path::Tunnel);
        let Some(paths) = s.paths.as_mut() else { return };
        log!("session {id}: tunnel {} is over ({gone:?})", paths.n);
        let worked = std::mem::take(&mut paths.up);
        (paths.tunnel, paths.key) = (None, None);
        if worked && paths.since.elapsed() >= GOOD {
            paths.broken = 0;
        }
        match gone {
            Gone::Cut => {
                paths.next = Some(Instant::now() + WAITS[paths.broken.min(WAITS.len() - 1)]);
                paths.broken += 1;
            }
            // The server is about to say why.
            Gone::Ended => paths.next = None,
            Gone::Never => (paths.next, paths.never) = (None, true),
        }
        if matches!(s.files_way, Some(Way::Tunnel(_))) {
            self.leave_files_way(id);
        }
        self.settle(id);
        if self.no_path_left(id) {
            return self.lost(id);
        }
        self.offer_if_due(id);
    }

    /// WebRTC failed. True when the session goes on without it.
    pub(super) fn rtc_gone(&mut self, id: Uuid) -> bool {
        let Some(s) = self.sessions.get_mut(&id) else { return false };
        let Some(paths) = s.paths.as_mut() else { return false };
        if paths.never {
            return false;
        }
        log!("session {id}: WebRTC failed; the way through the server is left");
        // Nobody waits for its answer any more.
        paths.held = None;
        s.broke(Path::Rtc);
        if let Some(mut rtc) = s.rtc.take() {
            rtc.close();
        }
        s.rtc_up = false;
        if s.files_way == Some(Way::Rtc) {
            self.leave_files_way(id);
        }
        self.settle(id);
        true
    }

    fn no_path_left(&self, id: Uuid) -> bool {
        self.sessions.get(&id).is_some_and(|s| s.rtc.is_none() && s.paths.as_ref().is_some_and(|paths| paths.never))
    }

    fn offer_if_due(&mut self, id: Uuid) {
        let due = |paths: &Paths| paths.next.is_some_and(|next| next <= Instant::now());
        // While the server is away an offer could not be told, and nothing could be dialled.
        if self.device_token.is_some() && self.sessions.get(&id).and_then(|s| s.paths.as_ref()).is_some_and(due) {
            self.offer_tunnel(id);
        }
    }

    /// Called every second.
    pub(super) fn tick_paths(&mut self) {
        for id in self.session_ids() {
            self.tell(id);
            let Some(s) = self.sessions.get_mut(&id) else { continue };
            if !s.held_on_tunnel.is_empty() && s.tunnel_in_use().is_none_or(|tunnel| tunnel.silent() >= UNHEARD) {
                log!("session {id}: nothing comes through the server; what is held down is let go");
                s.let_go();
            }
            let Some(paths) = s.paths.as_ref() else { continue };
            if paths.pathless.is_some_and(|since| since.elapsed() >= PATHLESS) {
                self.error("CONNECTION_LOST", "The connection was lost.", Some(id));
                self.end(id, "connection_lost");
            } else if paths.tunnel.is_some() && !paths.up && paths.offered.elapsed() >= ALONE {
                self.tunnel_gone(id, Gone::Cut);
            } else {
                self.offer_if_due(id);
            }
        }
    }

    /// Brings everything in line with the paths that work now: who gets pictures and sound, what the session
    /// is called, and what the server and the app are told.
    pub(super) fn settle(&mut self, id: Uuid) {
        let (emit, audio) = (self.rtc_emit(id), self.config.audio);
        let works = |s: &Live| s.rtc_up || s.paths.as_ref().is_some_and(|paths| paths.up);
        // Only now, with a peer that proved its key, does the screen leave this computer.
        if self.sessions.get(&id).is_some_and(works) && !self.share(id) {
            return;
        }
        let Some(s) = self.sessions.get_mut(&id) else { return };
        let (works, on_tunnel) = (works(s), s.tunnel_in_use().is_some());
        if let Some(capture) = &s.capture {
            // WebRTC has them as soon as it connects: the page moves there when it sees one.
            let rtc = s.rtc.as_ref();
            capture.takers.set(Path::Rtc, s.rtc_up && rtc.is_some(), || rtc?.pictures());
            if let Some(tunnel) = s.paths.as_mut().and_then(|paths| paths.tunnel.as_mut()) {
                if !on_tunnel {
                    tunnel.no_pictures();
                }
                capture.takers.set(Path::Tunnel, on_tunnel, || tunnel.pictures());
            } else {
                capture.takers.set(Path::Tunnel, false, || None);
            }
        }
        s.settle_sound(audio, move |ok| emit(RtcEvent::AudioCapture(ok)));
        if let Some(paths) = s.paths.as_mut() {
            paths.pathless = if works { None } else { paths.pathless.or(Some(Instant::now())) };
        }
        if !works {
            s.let_go();
        }
        let state = match s.state {
            _ if works => "connected",
            "connecting" => "connecting",
            _ => "reconnecting",
        };
        let route = if !works {
            s.route
        } else if on_tunnel || !s.rtc_up {
            "server"
        } else {
            s.rtc_route
        };
        (s.state, s.route) = (state, route);
        self.tell(id);
    }

    /// Tells the server and the app how the session goes, if that is news. The page can change it as often
    /// as it likes, and the server closes the connection of a computer that says too much. So with a tunnel
    /// it is told once a second at most, and what is true then.
    fn tell(&mut self, id: Uuid) {
        let Some(s) = self.sessions.get_mut(&id).filter(|s| s.role == "host") else { return };
        let (state, route) = (s.state, s.route);
        let early = s.paths.is_some() && s.told_at.is_some_and(|at| at.elapsed() < TOLD_EVERY);
        if (state, route) == s.told || state == "connecting" || early {
            return;
        }
        (s.told, s.told_at) = ((state, route), Some(Instant::now()));
        match state {
            "connected" => self.send("rtc.state", id, json!({"state": state, "route": route})),
            _ => self.send("rtc.state", id, json!({"state": state})),
        }
        self.emit_session(id, "");
    }

    // ------------------------------------------------------------------ files and clipboard

    /// A files message came this way. The page chooses the way with the first one, and may choose again
    /// when that is cut, which it can see before this computer does. False: from a way that was left.
    pub(super) fn choose_files_way(&mut self, id: Uuid, way: Way) -> bool {
        let Some(s) = self.sessions.get(&id) else { return false };
        let Some(paths) = s.paths.as_ref().filter(|_| s.files_way != Some(way)) else { return true };
        let left = match way {
            Way::Rtc => paths.left_rtc,
            Way::Tunnel(n) => n <= paths.left_n,
        };
        if left {
            return false;
        }
        self.leave_files_way(id);
        let Some(s) = self.sessions.get_mut(&id) else { return false };
        s.files_way = Some(way);
        if let (Some(wire), Some(transfers)) = (s.files_wire(), s.files.as_mut()) {
            transfers.go_on(wire);
        }
        true
    }

    /// The files' way is cut: what was under way there fails, as when the session ends.
    fn leave_files_way(&mut self, id: Uuid) {
        let Some(s) = self.sessions.get_mut(&id) else { return };
        let Some(paths) = s.paths.as_mut() else { return };
        match s.files_way.take() {
            Some(Way::Rtc) => paths.left_rtc = true,
            Some(Way::Tunnel(n)) => paths.left_n = n,
            None => return,
        }
        // Dropping it ends the worker, which removes what is not complete.
        s.relay = None;
        for update in s.files.as_mut().map(files::Transfers::cut).unwrap_or_default() {
            self.file_update(id, update);
        }
    }

    /// A clipboard message. On WebRTC it has a channel of its own and can overtake the word of the move
    /// there, so it waits for that a moment.
    pub(super) fn clipboard_arrived(&mut self, id: Uuid, way: Way, data: Vec<u8>) {
        let internal = self.internal.clone();
        let Some(s) = self.sessions.get_mut(&id) else { return };
        if s.role != "host" || s.applies(way) {
            return self.clipboard_message(id, way, &data);
        }
        if !s.may("clipboard") || matches!(self.config.clipboard, ClipboardMode::Off) {
            return;
        }
        match s.paths.as_mut() {
            Some(paths) if way == Way::Rtc && paths.held.is_none() && data.len() <= clipboard::MAX_MESSAGE => {
                paths.held_count += 1;
                let number = paths.held_count;
                paths.held = Some((number, data));
                tokio::spawn(async move {
                    tokio::time::sleep(HELD).await;
                    let _ = internal.send(Internal::Path(id, Way::Rtc, RtcEvent::ClipboardLate(number), None));
                });
            }
            _ => busy(s, way),
        }
    }

    /// WebRTC is used and up now: what waited for that counts.
    pub(super) fn take_held(&mut self, id: Uuid) {
        let Some(s) = self.sessions.get_mut(&id).filter(|s| s.applies(Way::Rtc)) else { return };
        if let Some((_, held)) = s.paths.as_mut().and_then(|paths| paths.held.take()) {
            self.clipboard_message(id, Way::Rtc, &held);
        }
    }

    pub(super) fn clipboard_late(&mut self, id: Uuid, number: u64) {
        let Some(s) = self.sessions.get_mut(&id) else { return };
        if let Some(paths) = s.paths.as_mut()
            && paths.held.take_if(|held| held.0 == number).is_some()
        {
            busy(s, Way::Rtc);
        }
    }
}

fn busy(s: &Live, way: Way) {
    if let Ok(message) = clipboard::encode(&clipboard::Message::Error { code: "busy".into() }) {
        s.say_clipboard(way, &message);
    }
}
