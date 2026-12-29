use libwebrtc::prelude::{I420Buffer, VideoBuffer};

use super::*;
use crate::{
    encode::Encoder,
    window::{PIECE, Window},
};

/// The bytes of pictures of a screen that is all in motion, 1920 x 1080 and the same made smaller
/// to 1280 x 720: those of the start, with whole pictures, and then those that go on. Measured on
/// 2026-12-28 with `measure_motion` below: the real encoder at one width, held by `Pace` on a line
/// of 4 Mbit/s, and of 1 Mbit/s for the thin one.
struct Sizes {
    start: &'static [usize],
    then: &'static [usize],
}

/// Motion about as heavy as in the trial (grain 46 of `measure_motion`).
const WIDE_46: Sizes = Sizes {
    start: &[288_038, 181_108],
    then: &[
        125_156, 117_990, 118_332, 117_723, 118_380, 116_500, 114_496, 117_136, 116_267, 115_850, 115_700, 115_587, 115_276, 116_316,
        114_014, 118_668, 116_966, 120_148,
    ],
};
const NARROW_46: Sizes = Sizes {
    start: &[174_489, 102_430, 100_858, 102_337, 101_252, 100_817, 101_750, 102_350, 101_584, 101_008, 99_199, 49_905],
    then: &[
        41_362, 39_196, 39_149, 40_177, 40_222, 41_038, 40_576, 39_410, 41_693, 40_020, 40_606, 40_419, 39_772, 39_709, 40_519, 40_065,
        40_324, 40_933,
    ],
};
const NARROW_46_THIN: Sizes = Sizes {
    start: &[102_322],
    then: &[
        83_246, 84_170, 84_151, 86_030, 84_666, 83_736, 81_801, 84_940, 82_873, 82_877, 83_686, 83_575, 85_420, 83_850, 82_737, 81_749,
        85_917, 86_157,
    ],
};
/// Heavier motion (grain 52).
const WIDE_52: Sizes = Sizes {
    start: &[309_999, 195_537, 195_183, 194_906, 194_448, 193_265, 190_958],
    then: &[139_769, 132_004, 132_366, 130_923, 133_260, 132_396, 133_695, 134_365, 133_728, 132_995, 130_044, 130_508, 128_187, 129_456],
};
const NARROW_52: Sizes = Sizes {
    start: &[184_380],
    then: &[
        112_734, 112_655, 112_526, 111_125, 110_460, 113_003, 112_166, 113_744, 111_015, 109_564, 109_558, 108_147, 110_321, 110_833,
        111_357, 112_028, 113_600, 113_110,
    ],
};

/// Pictures of screens with text, which are much smaller. Measured on 2026-12-28 with `measure_text`
/// below: the project's 31 screenshots at 1920 and at 1280, from 300 to 12,000 kbit/s. Each a small
/// one, one in the middle and the largest: whole pictures, windows that open, and one step of scrolling.
const TEXT: [[usize; 2]; 3] = [[11_568, 6_613], [29_083, 19_650], [75_625, 45_628]];
const WINDOW: [[usize; 2]; 3] = [[4_951, 3_352], [18_180, 11_630], [49_812, 29_154]];
const SCROLL: [[usize; 2]; 3] = [[750, 457], [3_885, 2_416], [14_983, 11_155]];
/// Letters, one after the other. Most are 21 to 117 bytes. At a low rate the encoder uses some of
/// them to make the rest of the screen finer.
const LETTERS: [usize; 10] = [39, 931, 22, 3_960, 55, 117, 2_350, 21, 79, 6_857];

/// Another window comes to the front every 20 s, and the encoder makes a whole picture unasked.
const UNASKED_MS: u64 = 20_000;

/// How a picture is asked for.
struct Ask {
    /// The time since the start, and when the last picture was made.
    ms: u64,
    before: u64,
    now: Instant,
    whole: bool,
    kbps: u32,
    width: u32,
}

impl Ask {
    /// Whether something that comes every so many milliseconds came since the last picture. What had
    /// to wait is still there with the next one.
    fn every(&self, ms: u64) -> bool {
        self.ms / ms != self.before / ms
    }

    fn of(&self, sizes: [usize; 2]) -> usize {
        sizes[usize::from(self.width == NARROW)]
    }
}

/// A picture that was acknowledged.
#[derive(Debug, Clone, Copy)]
struct Shown {
    n: u32,
    sent: u64,
    took: u64,
    bytes: usize,
    whole: bool,
    width: u32,
}

struct Seen {
    asks: Vec<Ask>,
    shown: Vec<Shown>,
    /// The rate and the width in each millisecond.
    rate: Vec<u32>,
    width: Vec<u32>,
    /// The bytes on the line in each millisecond.
    on_line: Vec<usize>,
    /// Of each packet of sound: when it was made, and how many milliseconds it stood in line.
    sound: Vec<(u64, u64)>,
}

impl Seen {
    fn share_under(&self, ms: u64) -> f64 {
        self.shown.iter().filter(|shown| shown.took < ms).count() as f64 / self.shown.len() as f64
    }

    fn after(&self, ms: u64) -> impl Iterator<Item = &Shown> {
        self.shown.iter().filter(move |shown| shown.sent >= ms)
    }

    /// How long after it happened a person sees what changed on the screen at `ms`.
    fn delay(&self, ms: u64) -> u64 {
        self.after(ms).next().map_or(u64::MAX, |shown| shown.sent + shown.took - ms)
    }

    /// Prints what the report needs. Seen with `--nocapture`.
    fn print(&self, name: &str) {
        let mut took: Vec<_> = self.shown.iter().map(|shown| shown.took).collect();
        took.sort();
        let part = |percent: usize| took[(took.len() - 1) * percent / 100];
        let rates: Vec<_> = self.rate.iter().step_by(1000).collect();
        println!(
            "{name}: {} pictures in {} s, {} / {} / {} ms (half, 95 of 100, slowest), kbit/s each second {rates:?}",
            took.len(),
            rates.len(),
            part(50),
            part(95),
            part(100)
        );
        println!("  width: {:?}", self.turns());
    }

    /// When the width changed, and to what.
    fn turns(&self) -> Vec<(usize, u32)> {
        let changes = self.width.windows(2).enumerate().filter(|(_, pair)| pair[0] != pair[1]);
        changes.map(|(at, pair)| (at + 1, pair[1])).collect()
    }
}

/// The line at one moment: how many kbit/s fit, and the milliseconds there and back.
#[derive(Clone, Copy)]
struct Line {
    kbps: f64,
    delay: u64,
}

const fn line(kbps: f64) -> Line {
    Line { kbps, delay: 20 }
}

/// The ways there and back, and by how much later the page answers now and then, in milliseconds.
fn ways() -> impl Iterator<Item = (u64, u64)> {
    [20, 60, 100, 150, 250].into_iter().flat_map(|way| [0, 17, 60].map(|uneven| (way, uneven)))
}

fn delay(ms: u64, (way, uneven): (u64, u64)) -> u64 {
    way + ms * 7 % (uneven + 1)
}

/// A screen that gives 30 pictures a second, `Pace`, and a line that passes one picture after the
/// other. All in steps of a millisecond that no clock measures. `picture` gives the
/// bytes, or 0 when the screen is still and nothing is sent.
fn run(seconds: u64, line: impl Fn(u64) -> Line, picture: impl FnMut(&Ask) -> usize) -> Seen {
    run_with(seconds, line, page(FILM), picture)
}

/// The same with a screen of text.
fn run_text(seconds: u64, line: impl Fn(u64) -> Line, whole: [usize; 2], picture: impl FnMut(&Ask) -> usize) -> Seen {
    run_with(seconds, line, page(whole), picture)
}

/// A page that asks for a whole picture every so many milliseconds (0 for never), and what it
/// throws away without a word but for the number in the next `key`.
#[derive(Clone, Copy)]
struct Page<'a> {
    key_every: u64,
    key_until: u64,
    throws_away: Throws,
    /// When it is in the background: from and to. Then it throws all away. After it, it asks until a whole one came.
    away: &'a [(u64, u64)],
    /// When files go over the same line: from and to, and the bytes of each. Two at once, as in a session: the next
    /// one begins when the one before the last was read.
    file: (u64, u64),
    file_bytes: usize,
    /// The bytes of a whole picture, wide and narrow, at least. A still screen gives one too: the
    /// caller encodes the last picture again.
    whole: [usize; 2],
    sound: Beside,
}

/// Whether there is sound beside the pictures, and whether they are held back for it.
#[derive(Clone, Copy, PartialEq)]
enum Beside {
    Nothing,
    Sound,
    SoundFirst,
}

const fn page(whole: [usize; 2]) -> Page<'static> {
    Page {
        key_every: 0,
        key_until: u64::MAX,
        throws_away: Throws::Nothing,
        away: &[],
        file: (0, 0),
        file_bytes: usize::MAX,
        whole,
        sound: Beside::Nothing,
    }
}

/// A packet of sound with all that is around it. One goes every 20 ms.
const PACKET: f64 = 400.0;

const FILM: [usize; 2] = [WIDE_46.start[0], NARROW_46.start[0]];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Throws {
    Nothing,
    AllButWhole,
    All,
}

/// What is on the line.
#[derive(Clone, Copy)]
enum Frame {
    Picture(Shown),
    /// A piece of a picture that is not its last.
    Part,
    /// A packet of sound, and when it was made.
    Sound(u64),
    /// A piece of a file: its bytes, and when it was read. Half of the way is the way there.
    Piece(usize, u64),
}

fn run_with(seconds: u64, line: impl Fn(u64) -> Line, page: Page, mut picture: impl FnMut(&Ask) -> usize) -> Seen {
    let start = Instant::now();
    let mut pace = Pace::new(start);
    let mut seen = Seen { asks: vec![], shown: vec![], rate: vec![], width: vec![], on_line: vec![], sound: vec![] };
    // The pieces of pictures that wait beside sound.
    let (mut flow, mut held) = (Flow::new(pace.flow(), start), VecDeque::<(usize, Frame)>::new());
    // Of the files: what is left of the present one, all bytes sent and read, and where the last two ended.
    let (mut window, mut rest, mut sent_bytes, mut read_bytes, mut ends) = (Window::default(), page.file_bytes, 0, 0, [0; 2]);
    let mut queue: VecDeque<(f64, Frame)> = VecDeque::new();
    let mut acks: VecDeque<(u64, Frame)> = VecDeque::new();
    let (mut taken, mut arrived, mut before, mut width, mut lost) = (0, 0, 0, 0, false);
    let mut on_line = 0.0;
    for ms in 0..seconds * 1000 {
        let now = start + Duration::from_millis(ms);
        let Line { kbps: mut room, delay } = line(ms);
        while room > 0.0
            && let Some((bits, frame)) = queue.front_mut()
        {
            let passed = room.min(*bits);
            *bits -= passed;
            room -= passed;
            on_line -= if matches!(frame, Frame::Picture(_) | Frame::Part) { passed } else { 0.0 };
            if *bits <= 0.0 {
                // One connection: nothing overtakes.
                let at = (ms + delay).max(acks.back().map_or(0, |ack| ack.0));
                acks.push_back(match *frame {
                    Frame::Piece(bytes, _) => (at, Frame::Piece(bytes, at - delay / 2)),
                    picture => (at, picture),
                });
                queue.pop_front();
            }
        }
        while let Some((_, frame)) = acks.pop_front_if(|ack| ack.0 <= ms) {
            let shown = match frame {
                Frame::Picture(shown) => shown,
                Frame::Part => continue,
                Frame::Sound(made) => {
                    seen.sound.push((made, (ms - made).saturating_sub(delay)));
                    continue;
                }
                Frame::Piece(bytes, read) => {
                    read_bytes += bytes as u64;
                    // The page's clock began at another time.
                    window.read(read_bytes, read + 777, now);
                    continue;
                }
            };
            arrived = shown.n;
            let away = page.away.iter().any(|(from, to)| (*from..*to).contains(&ms));
            lost = away || lost && !shown.whole;
            if lost {
                continue;
            }
            if page.throws_away == Throws::Nothing || page.throws_away == Throws::AllButWhole && shown.whole {
                pace.acked(shown.n, now);
                seen.shown.push(Shown { took: ms - shown.sent, ..shown });
            }
        }
        let back = lost && ms % 300 == 0 && !page.away.iter().any(|(from, to)| (*from..*to).contains(&ms));
        if back || page.key_every > 0 && ms < page.key_until && ms % page.key_every == page.key_every / 2 {
            pace.whole_wanted(arrived, now);
        }
        if ms * 30 / 1000 >= taken {
            taken += 1;
            pace.beside_sound(page.sound == Beside::SoundFirst);
            if pace.may_encode(now) {
                // Another width needs a new encoder, and that begins with a whole picture.
                let whole = pace.whole() || pace.max_width() > width;
                let ask = Ask { ms, before, now, whole, kbps: pace.kbps(), width: pace.max_width() };
                let bytes = picture(&ask).max(if whole { ask.of(page.whole) } else { 0 });
                if bytes > 0 {
                    let n = seen.asks.len() as u32 + 1;
                    let whole = whole || ask.width != width;
                    (before, width) = (ms, ask.width);
                    pace.sent(n, bytes, width, whole, now);
                    on_line += bytes as f64 * 8.0;
                    let shown = Shown { n, sent: ms, took: 0, bytes, whole, width };
                    let last = (bytes - 1) / PIECE;
                    held.extend((0..last).map(|_| (PIECE, Frame::Part)));
                    held.push_back((bytes - last * PIECE, Frame::Picture(shown)));
                    seen.asks.push(ask);
                }
            }
            flow.set(pace.flow(), now);
        }
        if page.sound != Beside::Nothing && ms % 20 == 0 {
            queue.push_back((PACKET * 8.0, Frame::Sound(ms)));
        }
        while (page.sound != Beside::SoundFirst || flow.wait(now).is_zero())
            && let Some((bytes, frame)) = held.pop_front()
        {
            flow.sent(bytes, now);
            queue.push_back((bytes as f64 * 8.0, frame));
        }
        while held.is_empty() && (page.file.0..page.file.1).contains(&ms) && read_bytes >= ends[0] && window.room(rest.min(PIECE)) {
            let bytes = rest.min(PIECE);
            window.sent(bytes, now);
            queue.push_back((bytes as f64 * 8.0, Frame::Piece(bytes, 0)));
            (rest, sent_bytes) = (rest - bytes, sent_bytes + bytes as u64);
            if rest == 0 {
                (rest, ends) = (page.file_bytes, [ends[1], sent_bytes]);
            }
        }
        seen.rate.push(pace.kbps());
        seen.width.push(pace.max_width());
        seen.on_line.push((on_line / 8.0) as usize);
    }
    seen
}

/// Motion with the measured sizes.
fn motion_of(grain: u64) -> impl FnMut(&Ask) -> usize {
    let (mut number, mut width, mut window) = (0, 0, 0);
    move |ask| {
        if ask.whole || ask.width != width || ask.ms / UNASKED_MS != window {
            (number, width, window) = (0, ask.width, ask.ms / UNASKED_MS);
        }
        let Sizes { start, then } = match (grain, width) {
            (46, WIDE) => WIDE_46,
            (46, NARROW) if ask.kbps < 2_000 => NARROW_46_THIN,
            (46, NARROW) => NARROW_46,
            (52, WIDE) => WIDE_52,
            (52, NARROW) => NARROW_52,
            _ => panic!("nothing was measured for grain {grain} at {width}"),
        };
        number += 1;
        start.get(number - 1).copied().unwrap_or_else(|| then[(number - 1 - start.len()) % then.len()])
    }
}

fn motion() -> impl FnMut(&Ask) -> usize {
    motion_of(46)
}

/// Someone types every so many milliseconds, and a window opens now and then, both of them 0 for never.
fn typing(typing_ms: u64, window_ms: u64, window: [usize; 2]) -> impl FnMut(&Ask) -> usize {
    let mut letters = LETTERS.into_iter().cycle();
    move |ask| {
        if window_ms > 0 && ask.every(window_ms) {
            ask.of(window)
        } else if typing_ms > 0 && ask.every(typing_ms) {
            letters.next().unwrap()
        } else {
            0
        }
    }
}

/// A film whose pictures all have the same size.
fn film(sizes: [usize; 2]) -> impl FnMut(&Ask) -> usize {
    move |ask| ask.of(sizes)
}

#[test]
fn motion_on_4_mbit_is_seen_in_time() {
    let seen = run(60, |_| line(4_000.0), motion());
    seen.print("4 Mbit/s, motion");
    let share = seen.share_under(300);
    assert!(share >= 0.95, "only {share} of the pictures took less than 300 ms");
    assert!(seen.shown.len() > 60 * 3, "only {} pictures", seen.shown.len());
}

#[test]
fn a_line_of_20_mbit_is_used_within_30_s() {
    // The page shows a picture with the next one of its screen: 0 to 16 ms later.
    for (name, late) in [("20 Mbit/s, motion", 0), ("20 Mbit/s, motion, uneven", 17)] {
        let seen = run(30, |ms| Line { kbps: 20_000.0, delay: 20 + ms * 7 % late.max(1) }, motion());
        seen.print(name);
        assert_eq!(*seen.rate.last().unwrap(), 12_000);
    }
}

#[test]
fn a_line_that_falls_from_20_to_1_mbit_is_followed_within_3_s() {
    let seen = run(60, |ms| line(if ms < 35_000 { 20_000.0 } else { 1_000.0 }), motion());
    seen.print("20 to 1 Mbit/s at 35 s, motion");
    assert_eq!(seen.rate[34_999], 12_000);
    assert!(seen.rate[38_000..].iter().all(|kbps| (300..=1_050).contains(kbps)));
    for shown in seen.after(38_000) {
        // Three heavy ones in a row take a while on this line.
        assert!(shown.width == NARROW || shown.sent < 40_000);
        // Its own time on this line, the way, and no line of others before it.
        let alone = shown.bytes as u64 * 8 / 1_000 + 20;
        assert!(shown.took < alone + 150, "{shown:?} on its own would take {alone} ms");
    }
    assert!(seen.after(45_000).count() > 15, "the pictures go on");
}

#[test]
fn with_no_word_from_the_page_it_stops_within_2_s() {
    let away = |ms| line(if (35_000..40_000).contains(&ms) { 0.0 } else { 20_000.0 });
    let seen = run(50, away, motion());
    seen.print("20 Mbit/s, nothing passes from 35 to 40 s, motion");
    let sent: Vec<_> = seen.asks.iter().filter(|ask| ask.ms >= 34_900).collect();
    let back = sent.iter().position(|ask| ask.ms >= 40_000).unwrap();
    assert!(back <= 5 && sent[back - 1].ms < 37_000, "it went on for {back} pictures");
    // The line carries as much as before, and that is seen when the pictures that waited come through.
    assert!(seen.rate[41_000] > 10_000, "{} kbit/s after that", seen.rate[41_000]);
}

#[test]
fn a_page_that_never_answers_gets_three_pictures() {
    let seen = run(20, |_| Line { kbps: 20_000.0, delay: 1_000_000 }, motion());
    assert!((1..=3).contains(&seen.asks.len()), "{} pictures", seen.asks.len());
    assert!(seen.asks.last().unwrap().ms < 2_000);
}

#[test]
fn a_page_that_comes_back_asks_for_a_whole_picture_and_gets_it() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut pace = Pace::new(start);
    assert!(pace.may_encode(at(0)) && pace.whole());
    pace.sent(1, 50_000, WIDE, true, at(0));
    pace.acked(1, at(120));
    assert!(pace.may_encode(at(200)) && !pace.whole());
    // Asked for in between, it changes nothing else.
    pace.whole_wanted(1, at(200));
    assert!(pace.may_encode(at(200)) && pace.whole());
    pace.sent(2, 50_000, WIDE, true, at(200));
    assert!(!pace.whole());
    assert!((201..10_000).step_by(33).filter(|ms| *ms > 2_200).all(|ms| !pace.may_encode(at(ms))));
    pace.whole_wanted(2, at(10_000));
    assert!(pace.may_encode(at(10_000)) && pace.whole());
    // The old picture means nothing any more, nor does one that never was.
    pace.sent(3, 50_000, WIDE, true, at(10_000));
    pace.acked(2, at(10_010));
    pace.acked(77, at(10_010));
    assert_eq!(pace.waiting.len(), 1);
}

/// A page whose decoder starts again throws away what it has, and says so with `key`.
#[test]
fn a_key_gets_a_whole_picture_at_once() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut pace = Pace::new(start);
    pace.sent(1, 50_000, WIDE, true, at(0));
    pace.acked(1, at(120));
    pace.sent(2, 50_000, WIDE, false, at(200));
    assert!((233..1_000).step_by(33).all(|ms| {
        pace.may_encode(at(ms));
        !pace.whole()
    }));
    pace.whole_wanted(2, at(1_000));
    assert!(pace.may_encode(at(1_000)) && pace.whole());
    pace.sent(3, 50_000, WIDE, true, at(1_000));
    // The word for the picture that was thrown away comes after all.
    pace.acked(2, at(1_010));
    assert_eq!(pace.waiting.len(), 1);
    pace.acked(3, at(1_120));
    assert!((1_120..1_500).step_by(33).any(|ms| pace.may_encode(at(ms))) && !pace.whole());

    // Three on the way that will still arrive. The whole one goes beside them, and only one.
    let mut pace = Pace::new(start);
    pace.sent(1, 1_000, WIDE, true, at(0));
    pace.acked(1, at(20));
    for n in 2..=4 {
        pace.sent(n, 50_000, WIDE, false, at(20));
    }
    assert!(!pace.may_encode(at(50)));
    pace.whole_wanted(1, at(60));
    assert!(pace.may_encode(at(60)) && pace.whole());
    pace.sent(5, 50_000, WIDE, true, at(60));
    pace.whole_wanted(1, at(70));
    pace.whole_wanted(4, at(80));
    assert!(!pace.may_encode(at(80)), "the answer is on the way");
    assert!((80..160).step_by(10).all(|ms| !pace.may_encode(at(ms)) || !pace.whole()));
}

#[test]
fn a_key_while_its_answer_is_on_the_way_gets_no_other() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut pace = Pace::new(start);
    // The very first picture is an answer too.
    pace.sent(1, 50_000, WIDE, true, at(0));
    pace.whole_wanted(0, at(50));
    assert!((50..120).step_by(10).all(|ms| !pace.may_encode(at(ms)) || !pace.whole()));
    pace.acked(1, at(120));
    assert!(pace.may_encode(at(200)) && !pace.whole());

    // It arrived and was thrown away: then there is a next one, however long that took.
    pace.whole_wanted(1, at(300));
    pace.sent(2, 50_000, WIDE, true, at(300));
    pace.whole_wanted(1, at(9_000));
    assert!(!pace.may_encode(at(9_000)) || !pace.whole());
    pace.whole_wanted(2, at(9_100));
    assert!(pace.may_encode(at(9_100)) && pace.whole());

    // Numbers that make no sense: never sent, and older than what is known.
    pace.sent(3, 50_000, WIDE, true, at(9_100));
    pace.whole_wanted(77, at(9_110));
    pace.whole_wanted(1, at(9_110));
    assert!(pace.waiting.len() == 1 && !pace.whole());
}

#[test]
fn whatever_the_page_asks_the_line_holds_one_whole_picture_and_three_others() {
    // For 10 s, and then: kbit/s. The bytes of a whole picture, wide and narrow.
    for (first, then, [wide, narrow]) in [
        (20_000.0, 300.0, [100_000, 60_000]),
        (20_000.0, 500.0, [100_000, 60_000]),
        (300.0, 300.0, [100_000, 60_000]),
        (1_000.0, 1_000.0, [174_000, 174_000]),
        (4_000.0, 4_000.0, [288_000, 174_000]),
    ] {
        let line = |ms| line(if ms < 10_000 { first } else { then });
        for key_every in [100, 1_000, 2_500] {
            for throws_away in [Throws::Nothing, Throws::AllButWhole, Throws::All] {
                let picture = |ask: &Ask| if ask.whole { 0 } else { 30_000 };
                let seen = run_with(180, line, Page { key_every, throws_away, ..page([wide, narrow]) }, picture);
                let most = seen.on_line.iter().max().unwrap();
                let name = format!("{first}, then {then} kbit/s, a key every {key_every} ms, thrown away: {throws_away:?}");
                println!("{name}: at most {most} bytes on the line, {} pictures", seen.asks.len());
                assert!(*most <= wide + 3 * 30_000, "{name}: {most} bytes on the line");
                assert!(seen.asks.iter().filter(|ask| ask.ms > 170_000).count() > 0, "{name}: the pictures go on");
            }
        }
    }
}

/// The word can come between encoding a picture and sending it.
#[test]
fn a_key_is_not_lost_while_a_picture_is_encoded() {
    let start = Instant::now();
    let mut pace = Pace::new(start);
    pace.sent(1, 1_000, WIDE, true, start);
    assert!(pace.may_encode(start + Duration::from_millis(10)) && !pace.whole());
    pace.whole_wanted(1, start + Duration::from_millis(12));
    pace.sent(2, 1_000, WIDE, false, start + Duration::from_millis(15));
    assert!(pace.whole());
    pace.sent(3, 1_000, WIDE, true, start + Duration::from_millis(20));
    assert!(!pace.whole());
}

/// The lines, in kbit/s.
const LINES: [f64; 6] = [500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 20_000.0];
/// A photo or a colourful window is much more than text.
const PHOTO: [usize; 2] = [200_000, 100_000];
/// Films as `measure_motion` gave them once they go on: grain 16 at 4,000 kbit/s and at 1,000, grain
/// 46 and 52. The first one is made up: lighter than any of them when it is narrow.
const FILMS: [[usize; 2]; 5] = [[24_500, 12_000], [24_500, 27_000], [94_000, 55_000], [118_000, 40_500], [132_000, 112_000]];

fn assert_none(wrong: &[String], of: usize) {
    let some: Vec<_> = wrong.iter().step_by(wrong.len() / 40 + 1).cloned().collect();
    assert!(wrong.is_empty(), "{} of {of}, among them:\n{}", wrong.len(), some.join("\n"));
}

/// Half of the pictures a film could have is the least that the tests below take for a film that is
/// smooth: 15 a second for a light one on a good line.
const SMOOTH: f64 = 0.5;

impl Seen {
    /// The part of what the line could show of a film between two moments, with three pictures on the
    /// way at most and one for every picture of the screen. 1 is all of it.
    fn smooth(&self, from: u64, to: u64, line: Line) -> f64 {
        let shown = self.shown.iter().filter(|shown| (from..to).contains(&(shown.sent + shown.took)));
        let needs = |shown: &Shown| {
            let (ms, wait) = (shown.bytes as f64 * 8.0 / line.kbps, shown.bytes as f64 * 8.0 / line.kbps.min(MOST_KBPS));
            ((ms + line.delay as f64) / 3.0).max((wait / 33.4).ceil() * 33.4)
        };
        shown.map(needs).sum::<f64>() / (to - from) as f64
    }

    /// Pictures shown a second.
    fn hz(&self, from: u64, to: u64) -> f64 {
        self.shown.iter().filter(|shown| (from..to).contains(&(shown.sent + shown.took))).count() as f64 * 1000.0 / (to - from) as f64
    }

    /// The slowest letter of someone who types every so many milliseconds.
    fn slowest_letter(&self, from: u64, to: u64, every: u64) -> u64 {
        self.letters(from, to, every).last().copied().unwrap_or(0)
    }

    /// How long each of these letters took, the quickest first.
    fn letters(&self, from: u64, to: u64, every: u64) -> Vec<u64> {
        let mut took: Vec<_> = (from.div_ceil(every)..to / every).map(|n| self.delay(n * every)).collect();
        took.sort();
        took
    }
}

/// The case that every version before this one failed: the pictures of text are small, so none of them
/// showed that the line was as good as before.
#[test]
fn after_a_stop_text_is_wide_letters_are_quick_and_a_film_is_smooth() {
    let (mut wrong, mut runs) = (Vec::new(), 0);
    for way in ways() {
        for kbps in LINES {
            for stop in [500, 1_500, 3_000] {
                for size in 0..4 {
                    let (whole, window) = if size == 3 { (TEXT[2], PHOTO) } else { (TEXT[size], WINDOW[size]) };
                    // Motion, or only typing, and then a window opens just before the line stops.
                    for motion_before in [true, false] {
                        let end = 12_000 + stop;
                        let stops = |ms| Line { kbps: if (12_000..end).contains(&ms) { 0.0 } else { kbps }, delay: delay(ms, way) };
                        let (mut motion, mut typing, mut opened) = (motion(), typing(300, 0, [0; 2]), false);
                        let mut film = film(FILMS[runs % 5]);
                        let picture = |ask: &Ask| match ask.ms {
                            0..11_960 if motion_before => motion(ask),
                            11_960..30_000 if !std::mem::replace(&mut opened, true) => ask.of(window),
                            0..30_000 => typing(ask),
                            _ => film(ask),
                        };
                        let seen = run_text(60, stops, whole, picture);
                        runs += 1;
                        let name = format!("{kbps} kbit/s, way {way:?}, {stop} ms stop, sizes {size}, motion before {motion_before}");
                        // What was sent before the end of the motion has to pass first, and the window.
                        let before = window[0] + if motion_before { 3 * 118_000 } else { 0 };
                        let from = end + 3_000 + (before as f64 * 8.0 / kbps) as u64;
                        if let Some(at) = (from..30_000).find(|ms| seen.width[*ms as usize] == NARROW) {
                            wrong.push(format!("{name}: narrow at {at}"));
                        }
                        // The letter before it, the wait for the next picture of the screen, and its own time.
                        let most = 2 * (LETTERS[9] as f64 * 8.0 / kbps) as u64 + way.0 + way.1 + 60;
                        let slowest = seen.slowest_letter(from, 29_000, 300);
                        if slowest > most {
                            wrong.push(format!("{name}: a letter took {slowest} ms of {most}"));
                        }
                        let smooth = seen.smooth(50_000, 60_000, Line { kbps, delay: way.0 + way.1 / 2 });
                        if smooth < SMOOTH {
                            wrong.push(format!("{name}: a film with {smooth} of the pictures, {} kbit/s", seen.rate[55_000]));
                        }
                    }
                }
            }
        }
    }
    assert_none(&wrong, runs);
}

/// A tunnel can begin in the middle of a film, when nothing small ever showed how long the way is.
#[test]
fn a_film_is_smooth_on_every_line_and_its_width_does_not_swing() {
    let (mut wrong, mut runs) = (Vec::new(), 0);
    for way in ways() {
        for kbps in LINES {
            for sizes in FILMS {
                for typing_before in [true, false] {
                    let (mut typing, mut film) = (typing(300, 5_000, WINDOW[1]), film(sizes));
                    let picture = |ask: &Ask| if typing_before && ask.ms < 15_000 { typing(ask) } else { film(ask) };
                    let whole = if typing_before { TEXT[1] } else { FILM };
                    let seen = run_text(75, |ms| Line { kbps, delay: delay(ms, way) }, whole, picture);
                    runs += 1;
                    let name = format!("{kbps} kbit/s, way {way:?}, film {sizes:?}, typing before {typing_before}");
                    let smooth = seen.smooth(35_000, 75_000, Line { kbps, delay: way.0 + way.1 / 2 });
                    if smooth < SMOOTH {
                        wrong.push(format!("{name}: {smooth} of the pictures, {} kbit/s", seen.rate[70_000]));
                    }
                    if seen.turns().len() > 1 {
                        wrong.push(format!("{name}: the width swings {:?}", seen.turns()));
                    }
                    let mut late: Vec<_> = seen.after(35_000).map(|shown| shown.took as f64 - shown.bytes as f64 * 8.0 / kbps).collect();
                    late.sort_by(f64::total_cmp);
                    let late = late[late.len() * 90 / 100] - (way.0 + way.1) as f64;
                    if late > 200.0 {
                        wrong.push(format!("{name}: {late} ms late, {} kbit/s", seen.rate[70_000]));
                    }
                }
            }
        }
    }
    assert_none(&wrong, runs);
}

/// The line stops in the middle of a film, which goes on.
#[test]
fn a_film_is_smooth_again_after_a_stop() {
    let (mut wrong, mut runs) = (Vec::new(), 0);
    for way in ways() {
        for kbps in LINES {
            for stop in [500, 1_500, 3_000] {
                for sizes in FILMS {
                    let stops = |ms| Line { kbps: if (15_000..15_000 + stop).contains(&ms) { 0.0 } else { kbps }, delay: delay(ms, way) };
                    let seen = run_text(50, stops, FILM, film(sizes));
                    runs += 1;
                    let smooth = seen.smooth(35_000, 50_000, Line { kbps, delay: way.0 + way.1 / 2 });
                    // Narrow for a moment, as the line looks slow, and wide again.
                    if smooth < SMOOTH || seen.turns().len() > 2 {
                        let name = format!("{kbps} kbit/s, way {way:?}, {stop} ms stop, film {sizes:?}");
                        wrong.push(format!("{name}: {smooth} of the pictures, {} kbit/s, {:?}", seen.rate[45_000], seen.turns()));
                    }
                }
            }
        }
    }
    assert_none(&wrong, runs);
}

/// Typing and a window now and then, on a line that became thin after a film had shown a good one.
#[test]
fn a_line_that_becomes_thin_is_known_from_the_windows_that_open() {
    let (mut wrong, mut runs) = (Vec::new(), 0);
    for way in ways() {
        for kbps in [1_000.0, 2_000.0] {
            for window in WINDOW.into_iter().chain([TEXT[2]]) {
                for (typing_ms, window_ms) in [(100, 5_000), (330, 5_000), (330, 10_000)] {
                    let (mut motion, mut typing) = (motion(), typing(typing_ms, window_ms, window));
                    let picture = |ask: &Ask| if ask.ms < 15_000 { motion(ask) } else { typing(ask) };
                    let thin = |ms| Line { kbps: if ms < 20_000 { 20_000.0 } else { kbps }, delay: delay(ms, way) };
                    let seen = run_text(80, thin, TEXT[1], picture);
                    runs += 1;
                    let from = 20_000 + 10_000.max(2 * window_ms);
                    let slowest = seen.slowest_letter(from, 79_000, typing_ms);
                    let name = format!("{kbps} kbit/s, way {way:?}, typing every {typing_ms} ms, {window:?} every {window_ms} ms");
                    if slowest > 1_000 + way.0 + way.1 {
                        wrong.push(format!("{name}: a letter took {slowest} ms"));
                    }
                    if seen.width[from as usize..].contains(&NARROW) {
                        wrong.push(format!("{name}: narrow"));
                    }
                }
            }
        }
    }
    assert_none(&wrong, runs);
}

/// Between 3 and 10 Mbit/s every few seconds, and stops one after the other.
#[test]
fn a_restless_line_shows_what_it_can() {
    let (mut wrong, mut runs) = (Vec::new(), 0);
    for way in ways() {
        for every in [1_000, 2_000, 5_000] {
            for stops in [false, true] {
                for sizes in FILMS {
                    // 300 ms without anything every 1.5 s in 6 of 12 s.
                    let stopped = |ms| stops && ms % 12_000 < 6_000 && ms % 1_500 < 300;
                    let line = |ms| {
                        let kbps = if ms / every % 2 == 0 { 3_000.0 } else { 10_000.0 };
                        Line { kbps: if stopped(ms) { 0.0 } else { kbps }, delay: delay(ms, way) }
                    };
                    let (mut film, mut typing) = (film(sizes), typing(100, 4_000, WINDOW[1]));
                    let picture = |ask: &Ask| if ask.ms < 40_000 { film(ask) } else { typing(ask) };
                    let seen = run_text(80, line, TEXT[1], picture);
                    runs += 1;
                    let name = format!("way {way:?}, every {every} ms, stops {stops}, film {sizes:?}");
                    let smooth = seen.smooth(20_000, 40_000, Line { kbps: 5_000.0, delay: way.0 + way.1 / 2 });
                    let longest = seen.after(5_000).filter(|shown| shown.sent < 40_000).map(|shown| shown.took).max().unwrap();
                    let letter = seen.slowest_letter(43_000, 79_000, 100);
                    if smooth < 0.35 || longest > 1_300 + way.0 + way.1 || letter > 500 + 2 * way.0 + way.1 {
                        wrong.push(format!("{name}: {smooth} of the pictures, slowest {longest} ms, a letter {letter} ms"));
                    }
                    if seen.width[43_000..].contains(&NARROW) {
                        wrong.push(format!("{name}: narrow while someone types"));
                    }
                }
            }
        }
    }
    assert_none(&wrong, runs);
}

/// The sound waits for one piece of a picture and a little more, not for whole ones, and that costs the film
/// next to nothing.
#[test]
fn sound_does_not_wait_for_whole_pictures() {
    let mut wrong = vec![];
    let mut of = 0;
    for kbps in [1_000.0, 2_000.0, 4_000.0, 8_000.0, 20_000.0] {
        for (delay, uneven) in ways() {
            for grain in [46, 52] {
                let play = |sound| {
                    let line = |ms| Line { kbps, delay: self::delay(ms, (delay, uneven)) };
                    let seen = run_with(60, line, Page { sound, ..page(FILM) }, motion_of(grain));
                    let mut late: Vec<_> = seen.sound.iter().filter(|(made, _)| *made >= 10_000).map(|(_, late)| *late).collect();
                    late.sort();
                    (late[late.len() / 2], late[late.len() * 99 / 100], seen.hz(10_000, 60_000))
                };
                let (free, first) = (play(Beside::Sound), play(Beside::SoundFirst));
                println!("{kbps} kbit/s, way {delay}, uneven {uneven}, grain {grain}: {free:?} then {first:?}");
                of += 1;
                // Half of the packets and 99 of 100. On a thin line one picture that is not held back is long.
                let (half, most) = if kbps < 4_000.0 { (350, 1_100) } else { (150, 300) };
                if first.0 > half || first.1 > most.min(free.1 + 60) || first.2 < 0.8 * free.2 {
                    wrong.push(format!("{kbps} kbit/s, way {delay}, uneven {uneven}, grain {grain}: {free:?} then {first:?}"));
                }
            }
        }
    }
    assert_none(&wrong, of);
}

/// The pictures of the test agent's film on a line of 1 Mbit/s with sound, as scripts/e2e-tunnel.sh saw them on
/// 2026-12-29: their sizes vary by a factor of 2.
const VARIED: [usize; 145] = [
    72_454, 69_508, 68_216, 71_783, 89_166, 72_346, 89_302, 73_386, 68_917, 78_431, 72_795, 82_413, 74_363, 77_855, 67_549, 72_447, 89_111,
    47_628, 72_106, 89_810, 48_154, 78_845, 89_687, 47_699, 71_308, 71_726, 81_273, 83_012, 81_258, 84_027, 68_368, 72_445, 78_205, 68_376,
    78_500, 89_379, 72_453, 71_699, 81_137, 72_153, 76_192, 79_096, 77_875, 77_805, 72_227, 75_766, 78_050, 68_160, 72_596, 75_547, 73_911,
    77_093, 67_270, 72_893, 89_744, 48_132, 48_105, 73_253, 69_751, 75_034, 77_634, 68_020, 78_275, 77_463, 81_084, 47_628, 78_423, 77_376,
    81_497, 47_934, 78_990, 77_249, 44_647, 89_307, 77_085, 67_046, 74_096, 83_515, 45_262, 89_610, 72_445, 72_964, 69_089, 81_586, 47_801,
    77_910, 77_579, 45_163, 89_130, 71_451, 68_041, 71_889, 73_221, 82_057, 78_222, 47_452, 73_782, 71_634, 75_949, 77_091, 67_653, 77_995,
    77_094, 81_092, 45_379, 81_587, 83_915, 78_024, 72_313, 74_363, 72_065, 68_661, 72_026, 72_447, 77_118, 75_894, 74_755, 72_840, 72_901,
    48_286, 84_169, 68_463, 73_948, 83_009, 81_187, 47_403, 71_408, 72_396, 76_383, 78_705, 71_882, 82_273, 83_337, 81_342, 47_635, 71_168,
    71_947, 45_195, 81_544, 77_520, 83_804, 82_057, 83_801, 67_819, 77_850,
];

/// A small picture that stood in line passed for the way, and two of about the same size showed the line. So the rate
/// was far over what the line carries now and then, and the sound came 0.7 to 0.9 s late, at moments over 2.5 s.
#[test]
fn a_film_of_varied_pictures_does_not_fill_a_thin_line() {
    // The same film, and one whose pictures vary more: by a factor of 4.
    let more_varied = VARIED.map(|bytes| (bytes * 17 - 74_000 * 7) / 10);
    let mut wrong = vec![];
    for way in ways() {
        for (name, sizes, from) in
            [("as seen", VARIED, 4_000.0), ("more varied", more_varied, 4_000.0), ("from a fast line", VARIED, 20_000.0)]
        {
            // Some moments of the beginning are lucky, so there are several.
            let (mut over, mut late) = (0, vec![]);
            for first in (0..96).step_by(12) {
                let line = |ms| Line { kbps: if ms < 20_000 { from } else { 1_000.0 }, delay: delay(ms, way) };
                let mut next = first;
                let picture = |_: &Ask| {
                    next += 1;
                    sizes[next % sizes.len()]
                };
                let seen = run_with(140, line, Page { sound: Beside::SoundFirst, ..page([0, 0]) }, picture);
                over += seen.rate[50_000..].iter().filter(|rate| **rate > 1_000).count();
                late.extend(seen.sound.iter().filter(|(made, _)| *made >= 50_000).map(|(_, late)| *late));
            }
            late.sort();
            let (over, half, most) = (over as f64 / 7_200.0, late[late.len() / 2], late[late.len() * 99 / 100]);
            let name = format!("way {way:?}, {name}: over the line {over:.1} % of the time, the sound {half} ms late, 99 of 100 {most} ms");
            println!("{name}");
            if over > 1.0 || most > 500 {
                wrong.push(name);
            }
        }
    }
    assert_none(&wrong, 45);
}

/// On a line that is still thinner, or when a long way becomes a short one, two pictures of about the same size once
/// showed a rate of up to 12 Mbit/s, and the sound came up to 4 s late. The latest packet of all runs counts here.
#[test]
fn a_film_of_varied_pictures_never_holds_the_sound_up_for_seconds() {
    let smaller = VARIED.map(|bytes| bytes * 7 / 10);
    // The rate, the way for 20 s and the one after it, and by how many milliseconds the latest packet may be late.
    let cases = [
        ("500 kbit/s", 500.0, 20, 20, VARIED, 1_500),
        ("500 kbit/s, smaller pictures", 500.0, 20, 20, smaller, 1_000),
        ("700 kbit/s", 700.0, 20, 20, VARIED, 900),
        ("700 kbit/s, the way becomes short", 700.0, 250, 20, VARIED, 1_100),
        ("1 Mbit/s, the way becomes short", 1_000.0, 100, 20, VARIED, 750),
        ("1 Mbit/s, a long way becomes short", 1_000.0, 250, 20, VARIED, 750),
    ];
    let mut wrong = vec![];
    for (name, kbps, before, after, sizes, most) in cases {
        let mut latest: Vec<_> = (0..48)
            .map(|run| {
                let line = |ms| Line { kbps, delay: delay(ms, (if ms < 20_000 { before } else { after }, 17)) };
                let mut next = run * 3;
                let picture = |_: &Ask| {
                    next += 1;
                    sizes[next % sizes.len()]
                };
                let seen = run_with(80, line, Page { sound: Beside::SoundFirst, ..page([0, 0]) }, picture);
                seen.sound.iter().filter(|(made, _)| *made >= 15_000).map(|(_, late)| *late).max().unwrap()
            })
            .collect();
        latest.sort();
        let name = format!("{name}: the latest packet {} ms late in half of the runs, {} ms in the worst", latest[24], latest[47]);
        println!("{name}");
        if latest[47] > most {
            wrong.push(name);
        }
    }
    assert_none(&wrong, cases.len());
}

/// A look at the line ends also when few pictures come. While it lasts they go faster, and the sound waits longer.
#[test]
fn few_pictures_do_not_keep_the_sound_waiting() {
    let mut wrong = vec![];
    for (way, uneven) in ways() {
        for every in [500, 1_000] {
            let line = |ms| Line { kbps: 4_000.0, delay: delay(ms, (way, uneven)) };
            let bytes = 4_000 / 8 * every as usize * 6 / 10;
            let picture = |ask: &Ask| if ask.every(every) { bytes } else { 0 };
            let seen = run_with(60, line, Page { sound: Beside::SoundFirst, ..page([0, 0]) }, picture);
            let mut late: Vec<_> = seen.sound.iter().filter(|(made, _)| *made >= 10_000).map(|(_, late)| *late).collect();
            late.sort();
            let name = format!(
                "way {way}, uneven {uneven}, every {every} ms: 95 of 100 {} ms, 99 {} ms",
                late[late.len() * 95 / 100],
                late[late.len() * 99 / 100]
            );
            println!("{name}");
            if late[late.len() * 95 / 100] > if every == 500 { 145 } else { 215 } {
                wrong.push(name);
            }
        }
    }
    assert_none(&wrong, 30);
}

/// The other side of it: on a long way the rate has to rise, though no picture of the film is a small one. Held back
/// for the sound, the pictures of a thin line hide that it has become a fast one.
/// When the way becomes 400 ms long on 4 Mbit/s, or a thin line with such a way becomes a fast one, the rate often stays
/// low until a small picture comes: it looks as a thin line does. To take two pictures of about the same size for a proof
/// there held the sound up for seconds on thin lines (`..._never_holds_the_sound_up_for_seconds`).
#[test]
fn a_film_of_varied_pictures_uses_the_line_on_a_long_way() {
    // The line for 20 s and the one after it (kbit/s, way), and the least pictures a second in 9 of 10 runs and in half.
    let cases = [
        ((4_000.0, 20), (4_000.0, 200), 4.0, 5.5),
        ((20_000.0, 20), (20_000.0, 200), 6.0, 9.5),
        ((20_000.0, 20), (20_000.0, 400), 4.0, 5.5),
        ((1_000.0, 100), (4_000.0, 100), 5.5, 6.0),
        ((1_000.0, 100), (20_000.0, 100), 15.0, 16.5),
        ((1_000.0, 200), (4_000.0, 200), 5.0, 5.5),
        ((1_000.0, 200), (20_000.0, 200), 9.0, 10.5),
        ((4_000.0, 400), (20_000.0, 200), 10.0, 10.5),
    ];
    let mut wrong = vec![];
    for (before, after, most_runs, half) in cases {
        let mut hz: Vec<_> = (0..48)
            .map(|run| {
                let line = |ms| {
                    let (kbps, way) = if ms < 20_000 { before } else { after };
                    Line { kbps, delay: delay(ms, (way, 17)) }
                };
                let mut next = run * 3;
                let picture = |_: &Ask| {
                    next += 1;
                    VARIED[next % VARIED.len()]
                };
                run_with(80, line, Page { sound: Beside::SoundFirst, ..page([0, 0]) }, picture).hz(30_000, 80_000)
            })
            .collect();
        hz.sort_by(f64::total_cmp);
        let name = format!("{before:?}, then {after:?}: {:.1} pictures a second in 9 of 10 runs, {:.1} in half", hz[4], hz[24]);
        println!("{name}");
        if hz[4] < most_runs || hz[24] < half {
            wrong.push(name);
        }
    }
    assert_none(&wrong, cases.len());
}

/// Text that scrolls is no heavy motion, also right after a stop.
#[test]
fn text_that_scrolls_stays_wide() {
    let (mut wrong, mut runs) = (Vec::new(), 0);
    for way in ways() {
        for kbps in LINES {
            for stop in [0, 1_500] {
                for (size, scroll) in SCROLL.into_iter().enumerate() {
                    let line = |ms| Line { kbps: if (5_000..5_000 + stop).contains(&ms) { 0.0 } else { kbps }, delay: delay(ms, way) };
                    let seen = run_text(20, line, TEXT[size], |ask| if ask.ms % 4_000 < 2_500 { ask.of(scroll) } else { 0 });
                    runs += 1;
                    let own = (scroll[0] as f64 * 8.0 / kbps) as u64;
                    let slowest = seen.after(10_000).map(|shown| shown.took).max().unwrap();
                    // The largest steps are heavy motion on the slowest line: 240 ms each, 30 times a second.
                    let may_be_narrow = own > 200;
                    if !may_be_narrow && seen.width.contains(&NARROW) || slowest > 3 * own + way.0 + way.1 + 50 {
                        wrong.push(format!("{kbps} kbit/s, way {way:?}, {stop} ms stop, {scroll:?}: {slowest} ms, {:?}", seen.turns()));
                    }
                }
            }
        }
    }
    assert_none(&wrong, runs);
}

/// When the line stops during the very first picture, there is nothing to compare it with.
#[test]
fn a_stop_during_the_first_picture_leaves_nothing_behind() {
    let (mut wrong, mut runs) = (Vec::new(), 0);
    for way in ways() {
        for kbps in LINES {
            for stop in [500, 1_500, 3_000] {
                for whole in TEXT.into_iter().chain([PHOTO]) {
                    let stops = |ms| Line { kbps: if ms < stop { 0.0 } else { kbps }, delay: delay(ms, way) };
                    let (mut typing, mut film) = (typing(300, 0, [0; 2]), film(FILMS[runs % 5]));
                    let picture = |ask: &Ask| if ask.ms < 15_000 { typing(ask) } else { film(ask) };
                    let seen = run_text(45, stops, whole, picture);
                    runs += 1;
                    let name = format!("{kbps} kbit/s, way {way:?}, {stop} ms stop, whole {whole:?}");
                    let from = stop + 1_000 + (whole[0] as f64 * 8.0 / kbps) as u64;
                    let most = 2 * (LETTERS[9] as f64 * 8.0 / kbps) as u64 + way.0 + way.1 + 60;
                    let slowest = seen.slowest_letter(from, 14_000, 300);
                    let smooth = seen.smooth(35_000, 45_000, Line { kbps, delay: way.0 + way.1 / 2 });
                    if slowest > most || smooth < SMOOTH || seen.width[..15_000].contains(&NARROW) {
                        wrong.push(format!(
                            "{name}: a letter took {slowest} ms of {most}, {smooth} of the film's pictures, {:?}",
                            seen.turns()
                        ));
                    }
                }
            }
        }
    }
    assert_none(&wrong, runs);
}

/// A light film alone, whose every picture the line carries easily. It has nothing small that would show the way.
/// On a way up to 60 ms. On a longer or very uneven one, three pictures on the way are not enough for 30 a second.
#[test]
fn a_light_film_alone_has_all_its_pictures() {
    let mut wrong = Vec::new();
    for way in ways().filter(|(way, uneven)| *way <= 60 && *uneven <= 17) {
        for kbps in [8_000.0, 20_000.0, 50_000.0] {
            for file in [(0, 0), (20_000, 40_000)] {
                for sizes in &FILMS[..2] {
                    let line = |ms| Line { kbps, delay: delay(ms, way) };
                    let seen = run_with(80, line, Page { file, ..page(*sizes) }, film(*sizes));
                    let hz = seen.hz(50_000, 80_000);
                    println!("light film, {kbps} kbit/s, way {way:?}, file {file:?}: {hz} a second, {} kbit/s", seen.rate[79_999]);
                    if hz < 24.0 {
                        wrong.push(format!("{kbps} kbit/s, way {way:?}, file {file:?}: {hz} a second at {} kbit/s", seen.rate[79_999]));
                    }
                }
            }
        }
    }
    assert_none(&wrong, 48);
}

/// A file goes over the same line for 20 s, beside typing and windows or beside a film. It begins 2 s after a
/// window on purpose: right behind the largest one on 1 Mbit/s a letter takes up to about 1.6 s once.
#[test]
fn a_file_beside_it_disturbs_little_and_leaves_nothing_behind() {
    let (mut wrong, mut runs) = (Vec::new(), 0);
    for way in ways() {
        for kbps in LINES {
            let line = |ms| Line { kbps, delay: delay(ms, way) };
            let name = format!("{kbps} kbit/s, way {way:?}");
            for window in WINDOW {
                let beside = Page { file: (12_000, 32_000), ..page(TEXT[1]) };
                let seen = run_with(45, line, beside, typing(100, 5_000, window));
                runs += 1;
                // The way is there without a file too, and twice for a letter that waits for the `ack` of a
                // window. The largest window alone takes 400 ms of a line of 1 Mbit/s.
                let most = 2 * way.0 + way.1 + if window == WINDOW[2] { 1_250 } else { 1_000 };
                let slowest = seen.slowest_letter(3_000, 43_000, 100);
                if kbps >= 1_000.0 && slowest > most {
                    wrong.push(format!("{name}, {window:?}: a letter took {slowest} ms"));
                }
                if seen.width.contains(&NARROW) {
                    wrong.push(format!("{name}, {window:?}: narrow while someone types"));
                }
            }
            for sizes in [FILMS[0], FILMS[2], FILMS[3]] {
                let film_with = |file| run_with(60, line, Page { file, ..page(FILM) }, film(sizes));
                let (alone, beside) = (film_with((0, 0)), film_with((10_000, 30_000)));
                runs += 1;
                // In time, not in pictures: they can have another width.
                let line = Line { kbps, delay: way.0 + way.1 / 2 };
                let (before, after) = (alone.smooth(40_000, 60_000, line), beside.smooth(40_000, 60_000, line));
                // On a slow line with a long way a film alone cannot tell the one from the other.
                let least = if kbps <= 2_000.0 && way.0 >= 100 { SMOOTH } else { before.min(1.0) * 0.8 };
                if after < least {
                    wrong.push(format!("{name}, film {sizes:?}: {after} of the pictures after the file, {before} without it"));
                }
            }
        }
    }
    assert_none(&wrong, runs);
}

/// Files of 3 MB go for 5 minutes beside a heavy film. The two must not push each other away more and more: the
/// window of the files grew on what the film left on the line, and the film became slower because of the files.
#[test]
fn files_and_a_heavy_film_do_not_push_each_other_into_a_slow_state() {
    for (kbps, most) in [(2_000.0, 900), (1_000.0, 1_250)] {
        // Some moments of the beginning are lucky, so there are several.
        let halves = [0, 47, 141, 282, 423, 517, 611, 705].map(|later| {
            let beside = Page { file: (10_000 + later, 300_000), file_bytes: 3_000_000, ..page(FILM) };
            let seen = run_with(300, |_| Line { kbps, delay: 60 }, beside, film(FILMS[2]));
            let took = seen.letters(200_000, 298_000, 100);
            took[took.len() / 2]
        });
        println!("{kbps} kbit/s, a heavy film and files: half of the letters took {halves:?} ms in the last 100 s");
        assert!(halves.iter().all(|half| *half < most), "{kbps} kbit/s: {halves:?} ms");
    }
}

/// A tab in the background throws all away. That says nothing about the line, so the first picture
/// after it is as fine as the last one before.
#[test]
fn a_tab_that_was_hidden_leaves_the_rate_as_it_was() {
    for hidden in [1_000, 3_000, 30_000] {
        for kbps in [1_000.0, 4_000.0, 20_000.0] {
            for way in ways() {
                let line = |ms| Line { kbps, delay: delay(ms, way) };
                let away = [(20_010, 20_010 + hidden)];
                let seen = run_with(52, line, Page { away: &away, ..page(TEXT[1]) }, typing(100, 5_000, WINDOW[1]));
                let first = seen.asks.iter().find(|ask| ask.whole && ask.ms > 20_010).expect("a whole picture");
                let before = seen.rate[20_010];
                assert!(first.kbps * 10 >= before * 9, "{hidden} ms, {kbps} kbit/s, way {way:?}: {} after {before}", first.kbps);
                // And it stays so once a picture came through, but on a line that was slower than that rate.
                let after = seen.rate[21_010 + hidden as usize];
                assert!(kbps < 4_000.0 || after * 10 >= before * 9, "{hidden} ms, {kbps} kbit/s, way {way:?}: {after} after {before}");
            }
        }
    }
}

/// But a line that became thin meanwhile is noticed with the first pictures after it.
#[test]
fn a_line_that_became_thin_while_the_tab_was_hidden_is_noticed() {
    for way in ways() {
        let line = |ms| Line { kbps: if ms < 25_000 { 20_000.0 } else { 1_000.0 }, delay: delay(ms, way) };
        let seen = run_with(60, line, Page { away: &[(20_010, 30_000)], ..page(TEXT[1]) }, typing(100, 5_000, WINDOW[2]));
        let slowest = seen.slowest_letter(40_000, 58_000, 100);
        assert!(slowest <= 1_000 + way.0 + way.1, "way {way:?}: a letter took {slowest} ms");
        assert!(seen.rate[59_000] < 2_000 && !seen.width.contains(&NARROW), "way {way:?}: {} kbit/s", seen.rate[59_000]);
    }
    // In a film the age of the picture counts. The first one after it is a whole one, and one more goes behind it.
    let mut wrong = Vec::new();
    for sizes in [FILMS[2], FILMS[3]] {
        for kbps in [1_000.0, 2_000.0, 4_000.0] {
            for way in ways() {
                let line = |ms| Line { kbps: if ms < 25_000 { 20_000.0 } else { kbps }, delay: delay(ms, way) };
                let seen = run_with(60, line, Page { away: &[(20_010, 30_000)], ..page(FILM) }, film(sizes));
                let oldest = seen.slowest_letter(30_000, 58_000, 100);
                let most = ((FILM[0] + sizes[0]) as f64 * 8.0 / kbps) as u64 + way.0 + way.1 + 250;
                println!("{kbps} kbit/s after a hidden tab, way {way:?}, film {sizes:?}: the oldest picture {oldest} ms of {most}");
                if oldest > most {
                    wrong.push(format!("{kbps} kbit/s, way {way:?}, film {sizes:?}: a picture {oldest} ms old, {most} at most"));
                }
            }
        }
    }
    assert_none(&wrong, 90);
}

/// The way becomes longer, which looks like a full line until the way from before is forgotten.
#[test]
fn a_way_that_becomes_longer_costs_little() {
    let (mut wrong, mut runs) = (Vec::new(), 0);
    for uneven in [0, 17, 60] {
        for kbps in LINES {
            for more in [80, 130, 230] {
                for sizes in FILMS {
                    let line = |ms| Line { kbps, delay: delay(ms, (if ms < 15_000 { 20 } else { 20 + more }, uneven)) };
                    let (mut typing, mut film) = (typing(300, 4_000, WINDOW[1]), film(sizes));
                    let picture = |ask: &Ask| if (5_000..45_000).contains(&ask.ms) { film(ask) } else { typing(ask) };
                    let seen = run_text(60, line, TEXT[1], picture);
                    runs += 1;
                    let end = Line { kbps, delay: 20 + more + uneven / 2 };
                    let (soon, later) = (seen.smooth(16_000, 35_000, end), seen.smooth(35_000, 45_000, end));
                    if soon < 0.4 || later < SMOOTH {
                        wrong.push(format!(
                            "{kbps} kbit/s, {more} ms longer, uneven {uneven}, film {sizes:?}: {soon}, then {later} of the pictures"
                        ));
                    }
                }
            }
        }
    }
    assert_none(&wrong, runs);
}

/// Lines that change, stop and come back, typing, windows and films, a page that goes to the background and
/// comes back, all by chance for 40 s. Then the line stays as it is, with typing for 20 s and a film
/// for 30, or the other way round. Gives what a person would have noticed, if anything.
fn by_chance(seed: u64) -> Vec<String> {
    const CHANCE: u64 = 40_000;
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut chance = move |of: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % of
    };
    let kbps = LINES[seed as usize % 6];
    let way = ways().nth(seed as usize / 6 % 15).unwrap();
    let typing_first = chance(2) == 0;
    let sizes = FILMS[chance(5) as usize];
    let text = chance(3) as usize;
    // What the line passes from when, what the screen shows from when, and when the page is away.
    let (mut lines, mut screens, mut away) = (vec![(0, 20_000.0)], vec![(0, 0)], vec![]);
    let mut ms = 0;
    while ms < CHANCE {
        ms += 1 + chance(1_500);
        match chance(4) {
            0 | 1 => lines.push((ms, [0.0, 300.0, 1_000.0, 4_000.0, 20_000.0][chance(5) as usize])),
            2 => screens.push((ms, chance(4))),
            _ => away.push((ms, (ms + chance(4_000)).min(CHANCE))),
        }
    }
    lines.push((CHANCE, kbps));
    let end = CHANCE + if typing_first { 20_000 } else { 30_000 };
    screens.extend([(CHANCE, if typing_first { 1 } else { 3 }), (end, if typing_first { 3 } else { 1 })]);
    let at = |list: &[(u64, u64)], ms| list.iter().rev().find(|(from, _)| *from <= ms).unwrap().1;
    let line = |ms| Line { kbps: lines.iter().rev().find(|(from, _)| *from <= ms).unwrap().1, delay: delay(ms, way) };
    let (mut letters, mut windows, mut film) = (typing(200, 5_000, WINDOW[text]), typing(500, 700, PHOTO), film(sizes));
    let picture = |ask: &Ask| match at(&screens, ask.ms) {
        0 => 0,
        1 => letters(ask),
        2 => windows(ask),
        _ => film(ask),
    };
    // Every third page asks all the time.
    let key_every = if seed.is_multiple_of(3) { 700 } else { 0 };
    let seen = run_with(90, line, Page { key_every, key_until: CHANCE, away: &away, ..page(TEXT[text]) }, picture);

    let mut wrong = Vec::new();
    let most = seen.on_line.iter().max().unwrap();
    if *most > 4 * PHOTO[0] {
        wrong.push(format!("{most} bytes on the line"));
    }
    // What was still on the line when it came to rest, and one more that was allowed just then.
    let passed = 3_000 + way.0 + way.1 + ((seen.on_line[CHANCE as usize] + PHOTO[0]) as f64 * 8.0 / kbps) as u64;
    let (typing, film) = if typing_first { ((CHANCE + passed, end), (end, 90_000)) } else { ((end, 90_000), (CHANCE, end)) };
    // A film before the typing, or a window: three of it can be on the line.
    let typing_from = typing.0 + if typing_first { 0 } else { 3_000 + (3.0 * sizes[0] as f64 * 8.0 / kbps) as u64 };
    if let Some(ms) = (typing_from..typing.1).find(|ms| seen.width[*ms as usize] == NARROW) {
        wrong.push(format!("narrow at {ms} ms while someone types"));
    }
    let own = |bytes: usize| (bytes as f64 * 8.0 / kbps) as u64;
    let (letter, most) = (
        seen.slowest_letter(typing_from, typing.1 - 2_000, 200),
        own(TEXT[text][0] + WINDOW[text][0] + LETTERS[9]) + 2 * way.0 + way.1 + 250,
    );
    if letter > most {
        wrong.push(format!("a letter took {letter} ms of {most}"));
    }
    let film_from = film.0 + 20_000.min(film.1 - film.0 - 10_000);
    let smooth = seen.smooth(film_from, film.1, Line { kbps, delay: way.0 + way.1 / 2 });
    if smooth < SMOOTH && seen.hz(film_from, film.1) < 9.0 {
        wrong.push(format!("the film has {smooth} of its pictures at {} kbit/s", seen.rate[film.1 as usize - 1]));
    }
    let slowest = seen.after(film_from).filter(|shown| shown.sent < film.1).map(|shown| shown.took).max().unwrap_or(0);
    let most = 3 * own(sizes[0]) + way.0 + way.1 + 150;
    if slowest > most {
        wrong.push(format!("the film is {slowest} ms late of {most}"));
    }
    let empty = |ms: &usize| seen.on_line[*ms] == 0;
    let idle = (CHANCE as usize + 5_000..film.1 as usize).skip_while(|ms| *ms < film_from as usize).collect::<Vec<_>>();
    let longest = idle.split(|ms| !empty(ms)).map(<[usize]>::len).max().unwrap_or(0) as u64;
    if longest > way.0 + way.1 + 100 {
        wrong.push(format!("the line is empty for {longest} ms in the film"));
    }
    let turns = seen.turns().into_iter().filter(|(ms, _)| (film.0 as usize + 5_000..film.1 as usize).contains(ms)).count();
    if turns > 1 {
        wrong.push(format!("the width swings: {:?}", seen.turns()));
    }
    wrong
        .iter()
        .map(|wrong| format!("seed {seed}, {kbps} kbit/s, way {way:?}, film {sizes:?}, typing first {typing_first}: {wrong}"))
        .collect()
}

#[test]
fn whatever_happened_a_person_sees_what_the_line_can_show() {
    let wrong: Vec<_> = (1..=600).flat_map(by_chance).collect();
    assert_none(&wrong, 600);
}

/// The same for many more, to look at by hand.
#[test]
#[ignore = "takes long: cargo test --release -p remvanta-engine --lib many_more_by_chance -- --ignored --nocapture"]
fn many_more_by_chance() {
    let wrong: Vec<_> = (1..=40_000).flat_map(by_chance).collect();
    println!("{} of 40000:\n{}", wrong.len(), wrong.join("\n"));
}

/// Numbers that never were, words that come twice or late, times that stand still or jump, pictures
/// without a byte. Whatever it was, the pictures go on as soon as the page says something true.
#[test]
fn nonsense_does_no_harm() {
    for seed in 1..=300u64 {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut chance = move |of: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % of
        };
        let start = Instant::now();
        let (mut pace, mut n, mut ms) = (Pace::new(start + Duration::from_millis(5_000)), u32::MAX - 2_000, 5_000u64);
        for _ in 0..1_000 {
            ms = match chance(50) {
                0 => ms.saturating_sub(chance(3_000)),
                1 => ms + chance(100_000_000),
                2..10 => ms,
                _ => ms + chance(200),
            };
            let now = start + Duration::from_millis(ms);
            let any = n.wrapping_add(3).wrapping_sub(chance(12) as u32);
            match chance(6) {
                0 => pace.whole_wanted(any, now),
                1 | 2 => pace.acked(any, now),
                _ if pace.may_encode(now) => {
                    n += 1;
                    let whole = pace.whole() || chance(10) == 0;
                    pace.sent(n, [0, 1, 5_000, 300_000, 16_000_000][chance(5) as usize], pace.max_width(), whole, now);
                    assert!(pace.waiting.len() <= 4, "seed {seed}");
                }
                _ => {}
            }
            assert!((300..=12_000).contains(&pace.kbps()));
            assert!(!pace.whole || pace.waiting.iter().all(|sent| !sent.whole), "seed {seed}: two whole ones");
        }
        // It becomes honest: what is on the way arrives, and time goes on.
        let now = start + Duration::from_millis(ms.max(1) + 200_000_000);
        if chance(2) == 0 {
            pace.acked(n, now)
        } else {
            pace.whole_wanted(n, now)
        }
        assert!(pace.waiting.is_empty() && pace.may_encode(now), "seed {seed}");
    }
}

#[test]
fn a_quiet_screen_does_not_raise_the_rate() {
    for bytes in [3_000, 10_000] {
        let mut motion = motion();
        let quiet = |ask: &Ask| if ask.ms > 0 && ask.ms < 60_000 { bytes } else { motion(ask) };
        let seen = run(90, |_| line(4_000.0), quiet);
        seen.print(&format!("4 Mbit/s, pictures of {bytes} bytes, motion from 60 s"));
        assert!(seen.rate[59_999] <= 4_400, "{} kbit/s", seen.rate[59_999]);
        let slowest = seen.after(60_000).map(|shown| shown.took).max().unwrap();
        assert!(slowest < 700, "motion took up to {slowest} ms");
        assert!(seen.after(65_000).filter(|shown| shown.took >= 300).count() <= 4);
    }
}

#[test]
fn a_short_stop_does_not_cost_the_rate() {
    let stop = |ms| line(if (35_000..36_000).contains(&ms) { 0.0 } else { 20_000.0 });
    let seen = run(45, stop, motion());
    seen.print("20 Mbit/s, nothing passes for 1 s at 35 s, motion");
    assert!(seen.rate[37_000] > 10_000, "{} kbit/s", seen.rate[37_000]);
}

#[test]
fn typing_is_never_narrow() {
    // Every 10 s a new window, which is one big picture, and in between something small moves.
    let typing = |ask: &Ask| match ask.ms % 10_000 {
        0..40 => WIDE_46.start[0],
        1_000..3_000 => 20_000,
        _ => 3_000,
    };
    let seen = run(60, |_| line(4_000.0), typing);
    seen.print("4 Mbit/s, typing and new windows");
    assert!(seen.width.iter().all(|width| *width == WIDE));
}

/// Two more could be on the way, and the letter before is long off the line.
#[test]
fn after_2_s_without_a_word_nothing_is_encoded() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut pace = Pace::new(start);
    pace.sent(1, 20_000, WIDE, true, at(0));
    pace.acked(1, at(60));
    pace.sent(2, 40, WIDE, false, at(1_000));
    assert!((1_033..3_000).step_by(33).all(|ms| pace.may_encode(at(ms))));
    assert!((3_000..60_000).step_by(33).all(|ms| !pace.may_encode(at(ms))));
    pace.acked(2, at(60_000));
    assert!(pace.may_encode(at(60_000)));
}

#[test]
fn a_late_word_counts_for_the_pictures_before_it() {
    let start = Instant::now();
    let mut pace = Pace::new(start);
    for n in 1..=3 {
        assert!(pace.may_encode(start + Duration::from_millis(u64::from(n) * 10)));
        pace.sent(n, 1_000, WIDE, n == 1, start + Duration::from_millis(u64::from(n) * 10));
    }
    assert!(!pace.may_encode(start + Duration::from_millis(50)), "three are on the way");
    pace.acked(3, start + Duration::from_millis(60));
    assert!(pace.waiting.is_empty() && pace.may_encode(start + Duration::from_millis(60)));
}

/// 100 ms are too little for a cut and too much for a raise, until the time from before is forgotten.
#[test]
fn a_way_that_becomes_a_little_longer_is_forgotten() {
    let (mut number, mut motion) = (0, motion());
    let now_and_then_small = |ask: &Ask| {
        number += 1;
        if number % 10 == 0 { 3_000 } else { motion(ask) }
    };
    let seen = run(60, |ms| Line { kbps: 20_000.0, delay: if ms < 5_000 { 20 } else { 120 } }, now_and_then_small);
    seen.print("20 Mbit/s, 100 ms longer from 5 s, motion with small pictures in between");
    assert_eq!(*seen.rate.last().unwrap(), 12_000);
}

/// Pictures that always stand in line behind each other are never late enough to be noticed.
#[test]
fn a_line_that_is_always_a_little_full_is_noticed() {
    // As the real encoder made them of lighter motion (grain 16 below), then the same size for ever.
    let mut start = [162_765, 51_031, 33_203, 95_296, 109_415, 45_051, 31_973, 29_277, 27_123].into_iter();
    let seen = run(60, |_| line(2_000.0), |_| start.next().unwrap_or(33_000));
    seen.print("2 Mbit/s, pictures of 33000 bytes");
    let mut took: Vec<_> = seen.after(25_000).map(|shown| shown.took).collect();
    took.sort();
    assert!(took[took.len() / 2] < 250, "half of them took {} ms, and 152 is what they need", took[took.len() / 2]);
}

#[test]
fn a_thin_line_from_the_start_comes_to_rest() {
    for kbps in [500.0, 1_000.0, 2_000.0] {
        let seen = run(60, |_| line(kbps), motion());
        seen.print(&format!("{} Mbit/s, motion", kbps / 1000.0));
        assert_eq!(seen.asks.iter().filter(|ask| ask.whole).count(), 1, "a slow picture is no silence");
        assert!(seen.rate[10_000..].iter().all(|rate| (kbps * 0.6..=kbps * 1.1).contains(&f64::from(*rate))));
        // But for a look at the line now and then, where a second picture goes right after the first.
        let late = |shown: &&Shown| shown.took > (shown.bytes as f64 * 8.0 / kbps) as u64 + 20 + 150;
        let (all, late) = (seen.after(10_000).count(), seen.after(10_000).filter(late).collect::<Vec<_>>());
        assert!(late.len() * 20 <= all && late.iter().all(|shown| shown.took < 1_000), "{} of {all}: {late:?}", late.len());
    }
}

/// A small picture that comes quickly says nothing about big ones.
#[test]
fn small_pictures_in_between_do_not_hide_a_line_that_fell() {
    for every in [2, 3, 5] {
        let (mut number, mut motion) = (0, motion());
        let now_and_then_small = |ask: &Ask| {
            number += 1;
            if number % every == 0 { 3_000 } else { motion(ask) }
        };
        let seen = run(60, |ms| line(if ms < 35_000 { 20_000.0 } else { 1_000.0 }), now_and_then_small);
        seen.print(&format!("20 to 1 Mbit/s at 35 s, motion, every {every}. picture small"));
        assert!(seen.rate[41_000..].iter().all(|kbps| *kbps <= 1_050), "{:?}", seen.rate[41_000..].iter().max());
    }
}

#[test]
fn the_rate_keeps_within_its_ends() {
    let mut pace = Pace::new(Instant::now());
    pace.set(1.0);
    assert_eq!(pace.kbps(), 300);
    pace.set(1e9);
    assert_eq!(pace.kbps(), 12_000);
}

#[test]
fn heavy_motion_becomes_narrow_and_stays_so() {
    for grain in [46, 52] {
        let seen = run(60, |_| line(4_000.0), motion_of(grain));
        seen.print(&format!("4 Mbit/s, motion of grain {grain}"));
        assert!(matches!(seen.turns()[..], [(0..3_000, NARROW)]), "the width swings: {:?}", seen.turns());
        let after: Vec<_> = seen.after(3_000).collect();
        let in_time = after.iter().filter(|shown| shown.took < 300).count();
        assert!(in_time * 100 >= after.len() * 95, "only {in_time} of {} took less than 300 ms", after.len());
    }
}

#[test]
fn the_width_comes_back_when_the_motion_ends() {
    let after = |quiet: usize| {
        let mut motion = motion_of(52);
        move |ask: &Ask| if (20_000..30_000).contains(&ask.ms) { quiet } else { motion(ask) }
    };
    for (name, quiet) in [("a still screen", 0), ("typing", 3_000)] {
        let seen = run(40, |_| line(4_000.0), after(quiet));
        seen.print(&format!("4 Mbit/s, motion, from 20 to 30 s {name}"));
        assert!(
            matches!(seen.turns()[..], [(0..3_000, NARROW), (21_900..22_600, WIDE), (30_000..33_000, NARROW)]),
            "{name}: {:?}",
            seen.turns()
        );
    }
}

#[test]
fn a_line_that_stops_does_not_end_the_motion() {
    let stop = |ms| line(if (20_000..25_000).contains(&ms) { 0.0 } else { 4_000.0 });
    let seen = run(40, stop, motion_of(52));
    seen.print("4 Mbit/s, nothing passes from 20 to 25 s, motion of grain 52");
    assert!(matches!(seen.turns()[..], [(0..3_000, NARROW)]), "{:?}", seen.turns());
}

/// Measures the sizes above, and shows `Pace` with the real encoder on each line.
#[test]
#[ignore = "measures, and proves nothing: cargo test --release -p remvanta-engine --lib measure_motion -- --ignored --nocapture"]
fn measure_motion() {
    // How much the film's grain weighs. With 46 the motion is as heavy as in the trial of the plan:
    // it wants 22 Mbit/s at 30 pictures a second (25 there), and wide it gets 3.8 a second on 4 Mbit/s (3.6 there).
    for grain in [16, 46, 52, 64] {
        let (start, mut next) = (Instant::now(), encoded(grain, None));
        let bytes: usize = (0..90)
            .map(|n| {
                next(&Ask {
                    ms: n * 100 / 3,
                    before: 0,
                    now: start + Duration::from_millis(n * 100 / 3),
                    whole: n == 0,
                    kbps: 6_000,
                    width: WIDE,
                })
            })
            .sum();
        println!("grain {grain}: {} kbit/s at 30 pictures a second, 6000 asked for", bytes * 8 / 3_000);
        for width in [WIDE, NARROW] {
            let seen = run(30, |_| line(4_000.0), encoded(grain, Some(width)));
            seen.print(&format!("grain {grain}, 4000 kbit/s, always {width} wide"));
            println!("  {:?}", seen.shown.iter().map(|shown| shown.bytes).collect::<Vec<_>>());
        }
        for kbps in [1_000.0, 2_000.0, 3_000.0, 4_000.0, 6_000.0, 8_000.0, 20_000.0] {
            let seen = run(30, |_| line(kbps), encoded(grain, None));
            seen.print(&format!("grain {grain}, {kbps} kbit/s"));
            println!("  {:?}", seen.shown.iter().map(|shown| (shown.width, shown.bytes)).collect::<Vec<_>>());
        }
    }
}

/// The real encoder's pictures, at the width that is asked for or always at the same one.
fn encoded(grain: u64, always: Option<u32>) -> impl FnMut(&Ask) -> usize {
    let mut encoder: Option<(u32, Encoder)> = None;
    move |ask| {
        let width = always.unwrap_or(ask.width);
        let mut picture = draw(ask.ms, grain);
        if width == NARROW {
            picture = picture.scale(1280, 720);
        }
        if encoder.as_ref().is_none_or(|(before, _)| *before != width) {
            encoder = Some((width, Encoder::new(picture.width(), picture.height()).unwrap()));
        }
        let (_, encoder) = encoder.as_mut().unwrap();
        encoder.set_kbps(ask.kbps);
        encoder.encode(&picture, ask.whole, ask.now).unwrap().expect("a picture").data.len()
    }
}

/// A screen of 1920 x 1080 with a page of text that scrolls on the left and a film on the right.
fn draw(ms: u64, grain: u64) -> I420Buffer {
    const TEXT: usize = 600;
    let noise = |a: usize, b: usize| {
        let mut mixed = (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (b as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
        mixed = (mixed ^ mixed >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed ^ mixed >> 32
    };
    let (scrolled, time) = (ms as usize * 6 / 5, ms as f32 / 1000.0);
    let text = |row: usize, column: usize| {
        let (line, height) = ((row + scrolled) / 22, (row + scrolled) % 22);
        let (cell, across) = (column / 10, column % 10);
        let words = !line.is_multiple_of(5) && (5..30 + noise(line, 7) as usize % 90).contains(&cell);
        let letter = noise(line, cell);
        let ink = height < 14 && across < 8 && !letter.is_multiple_of(6) && letter >> (height / 2 * 4 + across / 2) & 1 == 1;
        if words && ink { 40 } else { 235 }
    };
    let film = |row: usize, column: usize| {
        let (x, y) = (column as f32 / 60.0, row as f32 / 45.0);
        let slow = (x + time * 3.0).sin() * (y - time * 2.0).cos() * 50.0;
        let fast = ((x * 3.0 - time * 5.0).sin() + (y * 4.0 + time * 4.0).cos()) * 20.0;
        (105.0 + slow + fast) as u8 + (noise(row / 2, column / 2 + scrolled / 3) % grain) as u8
    };
    let mut picture = I420Buffer::new(1920, 1080);
    let (stride, stride_u, stride_v) = picture.strides();
    let (y, u, v) = picture.data_mut();
    for (row, points) in y.chunks_mut(stride as usize).enumerate() {
        for (column, point) in points[..1920].iter_mut().enumerate() {
            *point = if column < TEXT { text(row, column) } else { film(row, column) };
        }
    }
    let colour = |column: usize| if column < TEXT / 2 { 0.0 } else { (column as f32 / 50.0 + time * 2.0).sin() * 30.0 };
    for (points, stride, sign) in [(u, stride_u, 1.0), (v, stride_v, -1.0)] {
        for points in points.chunks_mut(stride as usize) {
            for (column, point) in points[..960].iter_mut().enumerate() {
                *point = (128.0 + sign * colour(column)) as u8;
            }
        }
    }
    picture
}

/// Measures the pictures of screens with text, from a folder of BMP files 1920 wide. On a Mac, for each:
/// `sips -s format bmp --resampleWidth 1920 <screenshot> --out $REMVANTA_SHOTS/<name>.bmp`
#[test]
#[ignore = "measures, and proves nothing: REMVANTA_SHOTS=<folder> cargo test --release -p remvanta-engine --lib measure_text -- --ignored --nocapture"]
fn measure_text() {
    let mut files: Vec<_> = std::fs::read_dir(std::env::var("REMVANTA_SHOTS").unwrap()).unwrap().map(|file| file.unwrap().path()).collect();
    files.sort();
    let shots: Vec<_> = files.iter().map(|file| read_bmp(&std::fs::read(file).unwrap())).collect();
    for width in [WIDE, NARROW] {
        for kbps in [300, 500, 1_000, 4_000, 12_000] {
            let mut sizes: [Vec<usize>; 5] = Default::default();
            let mut errors = [0.0; 2];
            for (at, shot) in shots.iter().enumerate() {
                let (start, mut ms) = (Instant::now(), 0);
                let mut encoder = Encoder::new(width, width * 9 / 16).unwrap();
                encoder.set_kbps(kbps);
                let mut decoder = openh264::decoder::Decoder::new().unwrap();
                let mut encode = |luma: &[u8]| {
                    let mut picture = I420Buffer::new(1920, 1080);
                    let (y, u, v) = picture.data_mut();
                    y.copy_from_slice(luma);
                    u.fill(128);
                    v.fill(128);
                    let picture = if width == NARROW { picture.scale(1280, 720) } else { picture };
                    ms += 100;
                    let data = encoder.encode(&picture, false, start + Duration::from_millis(ms)).unwrap().unwrap().data;
                    let seen = decoder.decode(&data).unwrap().unwrap();
                    let (stride, original) = (openh264::formats::YUVSource::strides(&seen).0, picture.data().0);
                    let seen = openh264::formats::YUVSource::y(&seen);
                    let off: u64 = original
                        .chunks(picture.strides().0 as usize)
                        .zip(seen.chunks(stride))
                        .map(|(a, b)| a.iter().zip(b).map(|(a, b)| u64::from(a.abs_diff(*b)).pow(2)).sum::<u64>())
                        .sum();
                    (data.len(), 10.0 * (255.0f64.powi(2) * original.len() as f64 / off.max(1) as f64).log10())
                };
                let mut screen = shot.clone();
                let (bytes, error) = encode(&screen);
                sizes[0].push(bytes);
                errors[0] += error / shots.len() as f64;
                for letter in 0..10 {
                    for row in 0..14 {
                        for column in 0..8 {
                            let ink = (letter * 7 + row / 2 * 3 + column / 2 * 5) % 3 == 0;
                            screen[(500 + row) * 1920 + 600 + letter * 10 + column] = if ink { 40 } else { 235 };
                        }
                    }
                    sizes[1].push(encode(&screen).0);
                }
                for _ in 0..10 {
                    screen[200 * 1920..].rotate_left(60 * 1920);
                    sizes[2].push(encode(&screen).0);
                }
                let other = &shots[(at + 1) % shots.len()];
                for row in 190..890 {
                    screen[row * 1920 + 400..][..1100].copy_from_slice(&other[row * 1920 + 400..][..1100]);
                }
                let (bytes, error) = encode(&screen);
                sizes[3].push(bytes);
                errors[1] += error / shots.len() as f64;
                sizes[4].push(encode(&screen).0);
            }
            print!("{width} wide, {kbps} kbit/s (least, half, 90 of 100, most):");
            for (name, sizes) in ["whole", "letter", "scrolling", "window", "still"].iter().zip(&mut sizes) {
                sizes.sort();
                let part = |percent: usize| sizes[(sizes.len() - 1) * percent / 100];
                print!(" {name} {} {} {} {},", part(0), part(50), part(90), part(100));
            }
            println!(" PSNR whole {:.1} window {:.1}", errors[0], errors[1]);
        }
    }
}

/// The brightness of the upper 1080 rows of a BMP file that begins with its upper row, as `sips` makes them.
fn read_bmp(file: &[u8]) -> Vec<u8> {
    let number = |at: usize| i32::from_le_bytes(file[at..at + 4].try_into().unwrap());
    let (pixels, width, height, bytes) = (number(10) as usize, number(18), number(22), usize::from(file[28]) / 8);
    assert!(width == 1920 && height < 0, "{width} x {height}");
    let mut luma: Vec<_> = file[pixels..]
        .chunks_exact(bytes)
        .take(1920 * 1080)
        .map(|p| (16.0 + 0.098 * f32::from(p[0]) + 0.504 * f32::from(p[1]) + 0.257 * f32::from(p[2])) as u8)
        .collect();
    luma.resize(1920 * 1080, 235);
    luma
}
