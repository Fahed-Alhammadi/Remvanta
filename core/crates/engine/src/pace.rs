//! How many pictures the line can take, for pictures that go through the server. The encoder
//! keeps a screen sharp rather than small, so on a slow line the pictures become fewer and, in
//! heavy motion, narrower. Only numbers in here: no socket, no thread and no clock.
//!
//! Regularly, also on a still screen: `may_encode`. If yes, encode a picture (a whole one when
//! `whole` says so, at `kbps`, at most `max_width` wide), then `sent`. For each `ack`: `acked`.
//! For each `key`: `whole_wanted`.
//!
//! - **When**: at once if nothing is on the way. Else when the line had the time for what was sent
//!   before, at the rate, and with at most three on the way. So a rate that is too low costs no
//!   delay, and only few of the pictures of a film.
//! - **The rate** is a little under what the line was seen to carry. It goes up at once when
//!   pictures came through faster (`carried`): they cannot be faster than the line. It goes down
//!   when one is late (`lower_if_late`). A line that stopped for a moment looks slow then, until
//!   the next picture of some size came through. That does little harm, because of the other rules.
//! - **The way** there and back is not time on the line. The fastest picture shows how long it is,
//!   if it was a small one. A film alone has none, so now and then a few pictures go right after
//!   each other (`look`): how much later the others come shows the line.
//! - **The width** follows heavy motion only. A slow line alone never makes text blurred.
//! - **Beside sound** the pieces of a picture go little faster than the rate (`Flow`), so that the
//!   sound between them does not wait for a whole picture, or for all of a look.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const START_KBPS: f64 = 4_000.0;
const LEAST_KBPS: f64 = 300.0;
const MOST_KBPS: f64 = 12_000.0;
/// The rate stays a little under what the line was seen to carry. Else the pictures of a film stand
/// in line, each a little longer than the one before.
const JUST_UNDER: f64 = 0.95;
/// A picture this many milliseconds late means that the line is slower than the rate.
const LATE_MS: f64 = 150.0;
/// So many in a row that were this late stood in line behind others: the rate is a little too high. One picture shows
/// what the line carries only to a tenth or so, and the highest counts. All that followed each other for
/// `LONG_RUN_MS` show it well.
const QUEUE_MS: f64 = 50.0;
const QUEUED_IN_A_ROW: u32 = 8;
const LONG_RUN_MS: f64 = 1_500.0;

/// How many pictures may be on the way, and for how long without a word from the other side.
const MOST_WAITING: usize = 3;
const SILENCE: Duration = Duration::from_secs(2);

/// Half the time between two asks. A picture goes this much before its turn rather than up to a
/// whole ask after it: else a light film, whose pictures need just longer than from one ask to the
/// next, has only every second one. The next one waits for the rest too.
const HALF_ASK_MS: f64 = 17.0;

/// The fastest picture is forgotten after one to two times this, as the way can change.
const MEMORY: Duration = Duration::from_secs(10);
/// In a look at the line pictures go right after each other until they need this many milliseconds
/// at the rate, all together: two of a heavy film, more of a light one, one on a very slow line.
const LOOK_MS: f64 = 520.0;

const WIDE: u32 = 1_920;
const NARROW: u32 = 1_280;
/// A picture that needs longer than this at the rate is a heavy one. So many in a row are heavy
/// motion, and the pictures become narrow. One alone is only a new window, or the first.
const HEAVY_MS: f64 = 250.0;
const HEAVY_IN_A_ROW: u32 = 3;
/// They become wide again when the motion was over for this long.
const LIGHT_AGAIN: Duration = Duration::from_secs(2);
/// How much heavier the same motion can be in wide pictures. It is 2.25 times the points, and the
/// encoder makes more whole pictures when they come more slowly: up to 3 times was measured. The
/// rest is for a rate that goes up and down a little.
const WIDE_TO_NARROW: f64 = 4.0;

/// Beside sound a picture goes only so much faster than the rate: in the socket and in the line
/// nothing overtakes it. Much slower, and a line that carries more would not show it.
const FASTER: f64 = 1.3;
/// While the rate is not known it goes at least so much faster. A line that carries more shows it in a few steps.
const FASTER_TO_KNOW: f64 = 2.0;
/// So fast it goes in a look, also when the rate seems known: on a long way a picture that is held back shows the rate
/// that it was held to, and no more.
const FASTER_TO_LOOK: f64 = 1.8;
/// The next piece goes when the line needs only this many milliseconds for those before it.
const AHEAD_MS: f64 = 30.0;
/// A picture that raises the rate by more than this shows that it was not known.
const NOT_KNOWN: f64 = 1.1;
/// Beside sound a look is over after so many pictures, each alone on the line, that showed no more than the rate.
const LOOKED_ENOUGH: u32 = 3;

/// Holds the pieces of the pictures back while there is sound beside them.
pub struct Flow {
    /// How fast they go.
    kbps: f64,
    /// The bytes that the line still had to pass when the newest piece went, or the rate changed.
    ahead: (f64, Instant),
}

impl Flow {
    pub fn new(kbps: f64, now: Instant) -> Flow {
        Flow { kbps, ahead: (0.0, now) }
    }

    /// How fast they go from now on, as `Pace::flow` says.
    pub fn set(&mut self, kbps: f64, now: Instant) {
        self.ahead = (self.left(now), now);
        self.kbps = kbps;
    }

    fn left(&self, now: Instant) -> f64 {
        (self.ahead.0 - ms(self.ahead.1, now) * self.kbps / 8.0).max(0.0)
    }

    /// How long the next piece has to wait. Zero: it may go.
    pub fn wait(&self, now: Instant) -> Duration {
        let ms = self.left(now) * 8.0 / self.kbps - AHEAD_MS;
        Duration::from_secs_f64(ms.max(0.0) / 1000.0)
    }

    pub fn sent(&mut self, bytes: usize, now: Instant) {
        self.ahead = (self.left(now) + bytes as f64, now);
    }
}

pub struct Pace {
    kbps: f64,
    /// When the rate was last lowered. It can be far too low then, as after a stop.
    lowered: Instant,
    /// A picture sent after that showed that the line carries about as much as the rate says.
    known: bool,
    /// The newest rate that was known.
    last_known: f64,
    /// The rate when a picture was last acknowledged.
    acked_kbps: f64,
    /// Pictures were thrown away and none was acknowledged since: only the encoder has the old rate. When they go is
    /// still judged with the low one, as the line can have become slow meanwhile.
    unsure: bool,
    /// The next picture has to be a whole one, and it does not wait for its turn.
    whole: bool,
    /// The pictures on the way, oldest first.
    waiting: VecDeque<Sent>,
    /// The bytes the line still had to pass when the newest picture was sent, with its own.
    in_line: (f64, Instant),
    /// When the other side was last heard.
    heard: Instant,
    /// The fastest picture of the newest stretch of `MEMORY` and of the one before: its time in
    /// milliseconds and its bytes. A stretch begins with a picture that has the line for itself:
    /// else a time with a queue in it would become the fastest. For the same reason: `is_faster`.
    fastest: [Option<(f64, usize)>; 2],
    stretch: Instant,
    /// Pictures are to go right after each other, to see what the line carries.
    look: bool,
    /// How many pictures of this look, each alone on the line, showed no more than the rate, one after the other.
    in_vain: u32,
    /// There is sound beside the pictures, so they are held back (`Flow`). A long way looks as a thin line does then.
    beside_sound: bool,
    /// How many of the newest acknowledged pictures stood in line.
    queued: u32,
    /// How many of the newest acknowledged pictures were heavy, one after the other.
    heavy: u32,
    /// In heavy motion: when the newest picture of it was acknowledged.
    in_motion: Option<Instant>,
}

#[derive(Clone, Copy)]
struct Sent {
    n: u32,
    bytes: usize,
    at: Instant,
    /// The newest picture before which nothing was on the way: when it was sent, and all bytes
    /// from it to this one.
    run: (Instant, usize),
    whole: bool,
    width: u32,
    /// As it looked when it was sent.
    heavy: bool,
}

fn ms(from: Instant, to: Instant) -> f64 {
    to.saturating_duration_since(from).as_secs_f64() * 1000.0
}

/// One bit in a millisecond is one kbit/s.
fn kbps_of(bytes: usize, ms: f64) -> f64 {
    bytes as f64 * 8.0 / ms.max(1.0)
}

impl Pace {
    pub fn new(now: Instant) -> Pace {
        Pace {
            kbps: START_KBPS,
            lowered: now,
            known: false,
            last_known: MOST_KBPS,
            acked_kbps: START_KBPS,
            unsure: false,
            whole: true,
            waiting: VecDeque::new(),
            in_line: (0.0, now),
            heard: now,
            fastest: [None; 2],
            stretch: now,
            look: false,
            in_vain: 0,
            beside_sound: false,
            queued: 0,
            heavy: 0,
            in_motion: None,
        }
    }

    /// Whether a picture may be encoded and sent now. Ask regularly, at best 30 times a second,
    /// also on a still screen and while nothing may be sent: a line that became slow and the end
    /// of heavy motion are noticed here.
    pub fn may_encode(&mut self, now: Instant) -> bool {
        let still_comes = self.waiting.iter().any(|sent| self.is_heavy(sent.bytes, sent.width));
        if !still_comes && self.in_motion.is_some_and(|newest| now.saturating_duration_since(newest) >= LIGHT_AGAIN) {
            self.in_motion = None;
            self.heavy = 0;
        }
        let Some(oldest) = self.waiting.front().copied() else { return true };
        self.lower_if_late(&oldest, now);
        if self.whole {
            return true;
        }
        // For a new stretch the line has to become empty.
        if now.saturating_duration_since(self.heard.max(oldest.at)) >= SILENCE || self.stretch_is_over(now) {
            return false;
        }
        let sent = self.waiting.back().map_or(0, |newest| newest.run.1);
        let look = self.look && self.own_ms(sent) < LOOK_MS;
        self.waiting.len() < MOST_WAITING && (look || self.still_in_line(now) <= self.kbps / 8.0 * HALF_ASK_MS)
    }

    /// Whether the pictures are held back for sound now. Say it before each `may_encode`.
    pub fn beside_sound(&mut self, is: bool) {
        self.beside_sound = is;
    }

    /// Whether the next picture has to be a whole one: the first, and one for a `key`.
    pub fn whole(&self) -> bool {
        self.whole
    }

    /// The page asked for a whole picture (`key`). `arrived` is the newest picture that came to it,
    /// shown or thrown away, so all up to that are off the line. When a whole one is still on the
    /// way that is the answer. Else one goes at once, beside the up to three others on the way. So
    /// the line never holds more than that, however often the page asks.
    pub fn whole_wanted(&mut self, arrived: u32, now: Instant) {
        self.heard = now;
        if let Some(at) = self.waiting.iter().position(|sent| sent.n == arrived) {
            self.waiting.drain(..=at);
            // They were thrown away, as in a tab in the background. Their time says nothing about the line.
            self.unsure = true;
        }
        self.whole |= !self.waiting.iter().any(|sent| sent.whole);
    }

    /// Picture `n` was given to the connection: how long it is, how wide it was made, and whether
    /// it is a whole one.
    pub fn sent(&mut self, n: u32, bytes: usize, width: u32, whole: bool, now: Instant) {
        // A `key` can have come since the picture was encoded. Only a whole one answers it.
        self.whole &= !whole;
        let (run, before) = match self.waiting.back() {
            Some(last) => ((last.run.0, last.run.1 + bytes), self.still_in_line(now).max(0.0)),
            None => ((now, bytes), 0.0),
        };
        if self.own_ms(run.1) >= LOOK_MS {
            self.look = false;
        }
        if self.waiting.is_empty() && self.stretch_is_over(now) {
            self.stretch = now;
            self.fastest = [None, self.fastest[0]];
            (self.look, self.in_vain) = (true, 0);
        }
        self.in_line = (before + bytes as f64, now);
        let heavy = self.is_heavy(bytes, width);
        self.waiting.push_back(Sent { n, bytes, at: now, run, whole, width, heavy });
    }

    /// The page has shown picture `n`. That counts for all before it too.
    pub fn acked(&mut self, n: u32, now: Instant) {
        let Some(at) = self.waiting.iter().position(|sent| sent.n == n) else { return };
        let sent = self.waiting.drain(..=at).next_back().expect("the one just found");
        self.heard = now;
        let took = ms(sent.at, now);
        if self.fastest[0].is_none_or(|fastest| self.is_faster(&sent, took, fastest)) {
            self.fastest[0] = Some((took, sent.bytes));
        }
        if std::mem::take(&mut self.unsure) {
            self.kbps = self.acked_kbps;
        }
        self.lower_if_late(&sent, now);
        let run_took = ms(sent.run.0, now);
        let run_carried = self.carried(sent.run.1, run_took);
        let carried = self.carried(sent.bytes, took).max(run_carried);
        self.known = sent.at >= self.lowered && carried * JUST_UNDER <= self.kbps * NOT_KNOWN;
        // Held back, a picture shows little more than the rate that it was held to. So it goes on step by step.
        // With few pictures none fills the line for a whole look, and the sound would go on waiting longer for each.
        if carried * JUST_UNDER > self.kbps * NOT_KNOWN {
            self.look |= self.beside_sound;
            self.in_vain = 0;
        } else if self.look && self.beside_sound && sent.run.1 == sent.bytes {
            self.in_vain += 1;
            self.look = self.in_vain < LOOKED_ENOUGH;
        }
        self.set(self.kbps.max(carried * JUST_UNDER));
        let (fastest_ms, fastest_bytes) = self.fastest();
        let in_line = took - fastest_ms - self.own_ms(sent.bytes.saturating_sub(fastest_bytes));
        self.queued = if in_line > QUEUE_MS { self.queued.saturating_add(1) } else { 0 };
        if run_took >= LONG_RUN_MS && self.queued >= QUEUED_IN_A_ROW {
            self.set(self.kbps.min(run_carried * JUST_UNDER));
        }
        self.acked_kbps = self.kbps;
        if self.known {
            self.last_known = self.kbps;
        }
        // Heavy when it was sent and still now. A line that stopped makes a light one look heavy
        // when it comes at last, and after that a rate that is too low until one came.
        self.heavy = if sent.heavy && self.is_heavy(sent.bytes, sent.width) { self.heavy.saturating_add(1) } else { 0 };
        if self.heavy >= HEAVY_IN_A_ROW {
            self.in_motion = Some(now);
        }
    }

    /// Measured as if the picture was wide. Else heavy motion would look light as soon as its
    /// pictures are narrow, and the width would swing.
    fn is_heavy(&self, bytes: usize, width: u32) -> bool {
        let as_wide = if width <= NARROW { WIDE_TO_NARROW } else { 1.0 };
        self.own_ms(bytes) * as_wide > HEAVY_MS
    }

    fn stretch_is_over(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.stretch) >= MEMORY
    }

    fn fastest(&self) -> (f64, usize) {
        self.fastest.iter().flatten().copied().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((0.0, 0))
    }

    /// Whether a picture shows the way better than the fastest one so far. One that was sent behind others can have
    /// stood in line, and a small one is still faster than a large one then. So it has to be faster by more than what
    /// its fewer bytes explain.
    fn is_faster(&self, sent: &Sent, took: f64, (fastest, bytes): (f64, usize)) -> bool {
        let alone = sent.run.1 == sent.bytes;
        took < fastest && (alone || took - self.own_ms(sent.bytes) < fastest - self.own_ms(bytes))
    }

    /// Whether the time of the fastest picture can be taken for the way of one with so many bytes.
    /// Of two that are about as long it only shows that both need as long. What is a little wrong in the
    /// two times counts more the fewer bytes are between them. On a line so slow that a picture is longer
    /// than a look, only single ones are compared, and one too fast fills it for seconds: there it takes more.
    fn shows_the_way(&self, bytes: usize) -> bool {
        let fastest = self.fastest().1;
        if self.own_ms(bytes) >= LOOK_MS { bytes >= 2 * fastest } else { 2 * bytes >= 3 * fastest }
    }

    /// How many kbit/s the line carries at least, when so many bytes needed that many milliseconds
    /// from the first being sent to the last being acknowledged, with nothing else before them.
    fn carried(&self, bytes: usize, took: f64) -> f64 {
        let (fastest_ms, fastest_bytes) = self.fastest();
        if self.shows_the_way(bytes) { kbps_of(bytes - fastest_bytes, took - fastest_ms) } else { kbps_of(bytes, took) }
    }

    /// Lowers the rate to what explains why a picture is late: one that was acknowledged, or the
    /// oldest on the way. That can be too low, when others stood in line before it.
    fn lower_if_late(&mut self, sent: &Sent, now: Instant) {
        // Late is what neither its own bytes explain nor those that were sent just before it.
        let (fastest_ms, fastest_bytes) = self.fastest();
        let late = |bytes: usize, at| ms(at, now) - fastest_ms - self.own_ms(bytes.saturating_sub(fastest_bytes));
        if late(sent.bytes, sent.at).min(late(sent.run.1, sent.run.0)) <= LATE_MS {
            return;
        }
        let carried = self.carried(sent.bytes, ms(sent.at, now));
        if carried * JUST_UNDER < self.kbps {
            (self.lowered, self.known) = (now, false);
        }
        self.set(self.kbps.min(carried * JUST_UNDER));
        (self.look, self.in_vain) = (true, 0);
        // So all that is on the way is still in line.
        self.in_line = (self.waiting.iter().map(|sent| sent.bytes as f64).sum(), now);
    }

    /// The bytes that the line did not have the time for yet, at the rate.
    fn still_in_line(&self, now: Instant) -> f64 {
        let (bytes, at) = self.in_line;
        bytes - ms(at, now) * self.kbps / 8.0
    }

    fn own_ms(&self, bytes: usize) -> f64 {
        bytes as f64 * 8.0 / self.kbps
    }

    fn set(&mut self, kbps: f64) {
        self.kbps = kbps.clamp(LEAST_KBPS, MOST_KBPS);
    }

    /// The bitrate for the encoder.
    pub fn kbps(&self) -> u32 {
        (if self.unsure { self.acked_kbps } else { self.kbps }).round() as u32
    }

    /// How fast the pieces of a picture go when there is sound beside them, for `Flow`. Only a line that is
    /// full shows what it carries. So while the rate is not known they go as fast as when it last was: after a
    /// stop that is what the line carries again.
    pub fn flow(&self) -> f64 {
        match (self.known, self.look) {
            (true, false) => self.kbps * FASTER,
            (true, true) => self.kbps * FASTER_TO_LOOK,
            (false, _) => (self.kbps * FASTER_TO_KNOW).max(self.last_known * FASTER),
        }
    }

    /// How wide the next picture may be at most: narrow in heavy motion. Ask after each
    /// `may_encode`, also when that says no. When the width goes up and the screen is still, the
    /// caller must encode the last picture again, else its text stays blurred.
    pub fn max_width(&self) -> u32 {
        if self.in_motion.is_some() { NARROW } else { WIDE }
    }
}

#[cfg(test)]
#[path = "pace_tests.rs"]
mod tests;
