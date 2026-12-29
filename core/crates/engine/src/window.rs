//! How much of the files may be on the way through the server, so that they do not stand in front
//! of the mouse and the picture. The buffers of the proxy and the server count too, so the other
//! end says how much it has read, and when by its own clock. How that changes shows whether
//! something piles up on the way there. The two clocks need not agree, and a word that is held up
//! on its way back, behind pictures, says nothing about the way there.
//!
//! The page has the same rule (`apps/console/src/viewer/window.ts`), and both are held to
//! `contracts/vectors/files-window.json`. Only numbers in here: no socket and no clock.
//!
//! The other end can say what it likes: that makes only this side's files slow or fast, between
//! the smallest window and the largest.

use std::{collections::VecDeque, time::Instant};

/// The most of a file's message in one frame, with the byte in front.
pub const PIECE: usize = 8 << 10;
/// The window at the start, and the smallest: two pieces, so that one can go while the word about
/// the other comes.
const FIRST: u64 = 64 << 10;
const LEAST: u64 = 16 << 10;
const MOST: u64 = 4 << 20;
/// With less than this above the way, in ms, the window grows, if half of it was used at least. With more
/// than that it shrinks.
const CALM: i64 = 100;
const PILED: i64 = 250;
/// The way is the shortest of so many ms, and of as many before them.
const STRETCH: i64 = 30_000;
/// The first stretch ends after so many ms: a file that began behind a picture took the wait for the way.
const SOON: i64 = 2_000;
/// The largest number that the page can say.
const LATEST: u64 = (1 << 53) - 1;

pub struct Window {
    size: u64,
    /// All bytes that ever went, and that the other end has read.
    sent: u64,
    read: u64,
    /// All times here are ms since the first bytes went.
    began: Option<Instant>,
    /// Where each frame that is on the way ends, counted as `sent` is, and when it went.
    under_way: VecDeque<(u64, i64)>,
    /// The shortest way there of this stretch and of the one before, as the other end's clock minus this one's.
    way: [Option<i64>; 2],
    stretch: i64,
    /// A new stretch begins with the line empty of files, else what stands in it becomes the way, and the window
    /// grows on top of it. Until more than so many bytes were read, only the smallest window may be on the way.
    empties: Option<u64>,
    shrunk: Option<i64>,
}

impl Default for Window {
    fn default() -> Self {
        Window {
            size: FIRST,
            sent: 0,
            read: 0,
            began: None,
            under_way: VecDeque::new(),
            way: [None; 2],
            stretch: SOON - STRETCH,
            empties: None,
            shrunk: None,
        }
    }
}

impl Window {
    /// Whether a frame with so many bytes may go now. One alone always may.
    pub fn room(&self, bytes: usize) -> bool {
        let size = if self.empties.is_some() { LEAST } else { self.size };
        self.sent == self.read || self.sent - self.read + bytes as u64 <= size
    }

    pub fn sent(&mut self, bytes: usize, now: Instant) {
        self.sent += bytes as u64;
        let now = self.ms(now);
        self.under_way.push_back((self.sent, now));
    }

    fn ms(&mut self, now: Instant) -> i64 {
        let began = *self.began.get_or_insert(now);
        i64::try_from(now.saturating_duration_since(began).as_millis()).unwrap_or(i64::MAX / 4)
    }

    /// The other end has read so many bytes since the beginning, the newest of them `at` this time of its
    /// own clock. What cannot be true changes nothing.
    pub fn read(&mut self, bytes: u64, at: u64, now: Instant) {
        if bytes <= self.read || bytes > self.sent || at > LATEST {
            return;
        }
        while self.under_way.front().is_some_and(|(end, _)| *end < bytes) {
            self.under_way.pop_front();
        }
        let Some((end, went)) = self.under_way.front().copied() else { return };
        if end == bytes {
            self.under_way.pop_front();
        }
        let now = self.ms(now);
        let took = at as i64 - went;
        if now - self.stretch >= STRETCH {
            // After a long rest what was before says nothing any more.
            self.way = [None, if now - self.stretch >= 2 * STRETCH { None } else { self.way[0] }];
            self.stretch = now;
            self.empties = Some(self.sent);
        }
        self.way[0] = Some(self.way[0].map_or(took, |way| way.min(took)));
        let more = took - self.way.iter().flatten().copied().fold(took, i64::min);
        let new = bytes - self.read;
        // Small files that go one after the other leave most of it empty, and so say nothing about the line.
        let used = (self.sent - self.read) * 2 >= self.size;
        self.read = bytes;
        // While the line is being emptied it only shrinks: when it just became slow, the old size would fill it again.
        let grows = used && self.empties.is_none();
        self.empties = self.empties.filter(|sent| bytes <= *sent);
        if more < CALM {
            self.size = if grows { (self.size + new).min(MOST) } else { self.size };
        } else if more > PILED && self.shrunk.is_none_or(|at| now - at >= now - went - more) {
            // Not before a word can show what the last time did: that takes the way there and back.
            self.size = (self.size * 7 / 10).max(LEAST);
            self.shrunk = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cmp::Reverse, collections::BinaryHeap, time::Duration};

    use serde_json::Value;

    use super::*;

    #[test]
    fn it_does_what_the_shared_examples_say() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../contracts/vectors/files-window.json");
        let file: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let examples = file["examples"].as_array().unwrap();
        assert!(examples.len() >= 5);
        for example in examples {
            let (mut window, began) = (Window::default(), Instant::now());
            for step in example["steps"].as_array().unwrap() {
                let now = began + Duration::from_millis(step["now"].as_u64().unwrap());
                match (step["sent"].as_u64(), step["read"].as_u64()) {
                    (Some(bytes), None) => window.sent(bytes as usize, now),
                    (None, Some(bytes)) => window.read(bytes, step["at"].as_u64().unwrap(), now),
                    _ => panic!("a step is one of both"),
                }
                assert_eq!(window.size, step["window"].as_u64().unwrap(), "{}: {step}", example["name"]);
                if let Some(room) = step["room"].as_object() {
                    for (bytes, fits) in room {
                        assert_eq!(window.room(bytes.parse().unwrap()), *fits, "{}: {step}", example["name"]);
                    }
                }
            }
        }
    }

    #[test]
    fn no_word_of_the_other_end_breaks_it() {
        let (mut window, began) = (Window::default(), Instant::now());
        for at in [u64::MAX, 0, 1 << 53, (1 << 53) - 1, 1, i64::MAX as u64] {
            for bytes in [u64::MAX, 0, 1] {
                window.sent(8_192, began);
                window.read(bytes, at, began);
                window.read(window.sent, at, began + Duration::from_secs(at % 100));
                assert!((LEAST..=MOST).contains(&window.size));
            }
        }
    }

    /// What is on the line beside the file.
    #[derive(Clone, Copy, Default)]
    struct Line {
        kbps: u64,
        way: u64,
        /// The word that was read waits up to so long behind pictures, a little longer each time for a second.
        late: u64,
        /// From the 30th second on the way there is so much longer.
        longer: u64,
        /// The other end takes no more than this. 0: all.
        disk_kbps: u64,
        /// What goes before the endless file: so many files of so many bytes, two at once as the page sends them.
        files: &'static [(u64, u64)],
        /// A picture of so many bytes is on the line when the file begins.
        picture: u64,
        /// From this ms on, the line carries only so many kbit/s. 0: it stays as it is.
        falls: (u64, u64),
    }

    /// Every frame of those files, and how much must have been read before it goes.
    fn frames_of(files: &[(u64, u64)]) -> Vec<(u64, u64)> {
        let (mut frames, mut sent, mut ends) = (Vec::new(), 0, vec![0, 0]);
        for bytes in files.iter().flat_map(|(count, bytes)| std::iter::repeat_n(*bytes, *count as usize)) {
            // Its offer, its bytes, and the word that it is complete.
            let pieces = std::iter::repeat_n(8_192, (bytes / 8_192) as usize).chain([bytes % 8_192 + 9]);
            for frame in std::iter::once(90).chain(pieces).chain([90]) {
                frames.push((frame, ends[ends.len() - 2]));
                sent += frame;
            }
            ends.push(sent);
        }
        frames.reverse();
        frames
    }

    /// A file on a line, with small messages first and with the frames as they are. Gives what it adds to
    /// the time of a message behind it, on average and at most for 95 of 100, in ms, and its share of
    /// what the line or the disk can take, in percent. Both once it has settled. Behind a picture: from 5
    /// to 15 s after the file began.
    fn on(line: Line) -> (u128, u128, u64) {
        let Seen { average, most, share, .. } = play(line);
        (average, most, share)
    }

    /// The same from the first moment on, and the longest wait in place of the share.
    fn waits(line: Line) -> (u128, u128, u128) {
        let Seen { average, most, longest, .. } = play(line);
        (average, most, longest)
    }

    struct Seen {
        average: u128,
        most: u128,
        longest: u128,
        share: u64,
        /// For so many ms a message had to wait longer than 1.5 s.
        late: u64,
    }

    fn play(line: Line) -> Seen {
        #[derive(PartialEq, Eq, PartialOrd, Ord)]
        enum What {
            Arrives(u64),
            Read(u64),
            Tell,
            Word(u64, u64),
            Mouse,
        }
        // One message of a file: 8 bytes, 32 KB, and a byte for each piece.
        const FRAMES: [u64; 5] = [8_192, 8_192, 8_192, 8_192, 13];
        let began = Instant::now();
        let after = |ms: u64| began + Duration::from_millis(ms);
        let (settled, end) = match line {
            Line { picture: 1.., .. } => (5, 15),
            Line { longer: 1.., .. } | Line { files: [_, ..], .. } | Line { falls: (1.., _), .. } => (100, 160),
            _ => (30, 90),
        };
        let (settled, end) = (after(settled * 1_000), after(end * 1_000));
        let takes = |bytes: u64, kbps: u64| Duration::from_micros(bytes * 8_000 / kbps);
        let (mut window, mut first, mut next) = (Window::default(), frames_of(line.files), 0);
        let settled = if line.files.is_empty() && line.falls.0 == 0 { settled } else { began };
        // When the line has passed so many bytes that begin at `from`, also when it falls meanwhile.
        let passes = |from: Instant, bytes: u64| {
            let (falls, whole) = (after(line.falls.0), from + takes(bytes, line.kbps));
            if line.falls.0 == 0 || whole <= falls {
                return whole;
            }
            let before = falls.saturating_duration_since(from).as_micros() as u64 * line.kbps / 8_000;
            from.max(falls) + takes(bytes - before.min(bytes), line.falls.1)
        };
        if first.is_empty() {
            first = vec![(70, 0), (90, 0)];
        }
        let (mut free, mut disk, mut back) = (began + takes(line.picture, line.kbps), began, began);
        let (mut read, mut told, mut newest, mut timer, mut file) = (0, 0, began, false, 0);
        let mut events = BinaryHeap::new();
        events.extend((0..end.duration_since(began).as_millis() as u64 / 50).map(|n| Reverse((after(50 * n + 7), What::Mouse))));
        let (mut waits, mut now) = (Vec::new(), began);
        loop {
            loop {
                let (bytes, once) = first.last().copied().unwrap_or((FRAMES[next % FRAMES.len()], 0));
                if !window.room(bytes as usize) || window.read < once {
                    break;
                }
                next += usize::from(first.pop().is_none());
                window.sent(bytes as usize, now);
                free = passes(free.max(now), bytes + 33);
                let longer = if now > after(30_000) { line.longer } else { 0 };
                events.push(Reverse((free + Duration::from_millis(line.way / 2 + longer), What::Arrives(bytes))));
            }
            let Some(Reverse((at, what))) = events.pop().filter(|Reverse((at, _))| *at < end) else { break };
            now = at;
            let mut tell = false;
            match what {
                What::Mouse if now > settled => waits.push(free.saturating_duration_since(now).as_millis()),
                What::Mouse => {}
                What::Arrives(bytes) if line.disk_kbps > 0 => {
                    disk = disk.max(now) + takes(bytes, line.disk_kbps);
                    events.push(Reverse((disk, What::Read(bytes))));
                }
                What::Arrives(bytes) => events.push(Reverse((now, What::Read(bytes)))),
                What::Read(bytes) => {
                    (read, newest) = (read + bytes, now);
                    file += if now > settled { bytes } else { 0 };
                    tell = read - told >= 8_192;
                    if !tell && !std::mem::replace(&mut timer, true) {
                        events.push(Reverse((now + Duration::from_millis(100), What::Tell)));
                    }
                }
                What::Tell => (timer, tell) = (false, read > told),
                What::Word(bytes, at) => window.read(bytes, at, now),
            }
            if tell {
                told = read;
                let behind = line.late * (now.duration_since(began).as_millis() as u64 % 1_000) / 1_000;
                back = back.max(now + Duration::from_millis(line.way / 2 + behind));
                // The other clock began at another time.
                events.push(Reverse((back, What::Word(read, newest.duration_since(began).as_millis() as u64 + 777))));
            }
        }
        waits.sort();
        let most = if line.disk_kbps > 0 { line.disk_kbps } else { line.kbps };
        let seconds = end.duration_since(settled).as_secs();
        let average = waits.iter().sum::<u128>() / waits.len() as u128;
        Seen {
            average,
            most: waits[waits.len() * 95 / 100],
            longest: waits[waits.len() - 1],
            share: file * 8 / (most * seconds * 10),
            late: waits.iter().filter(|ms| **ms > 1_500).count() as u64 * 50,
        }
    }

    #[test]
    fn a_file_leaves_room_and_still_uses_the_line() {
        for kbps in [300, 1_000, 4_000, 20_000] {
            for way in [20, 60, 150] {
                let line = Line { kbps, way, ..Line::default() };
                let kinds = [
                    ("free", line),
                    ("300 ms late", Line { late: 300, ..line }),
                    ("600 ms late", Line { late: 600, ..line }),
                    ("300 ms longer", Line { longer: 300, ..line }),
                    ("a slow disk", Line { disk_kbps: kbps / 2, ..line }),
                ];
                for (name, line) in kinds {
                    let (average, most, share) = on(line);
                    println!("{kbps} kbit/s, {way} ms, {name}: {average} ms more, {most} for 95 of 100, {share} %");
                    // Two pieces are all that the smallest window has: on the slowest line that is not enough
                    // when the word about them comes late.
                    let least = if kbps == 300 { 45 } else { 70 };
                    assert!(share >= least, "{share} % at {kbps} kbit/s, {way} ms, {name}");
                    assert!(average <= 400 && most <= 800, "{average} and {most} ms at {kbps} kbit/s, {way} ms, {name}");
                }
            }
        }
    }

    /// The first pieces waited behind the picture, and that wait must not be taken for the way for long.
    #[test]
    fn a_file_that_began_behind_a_big_picture_does_not_stay_in_front_of_the_mouse() {
        for kbps in [500, 1_000, 2_000] {
            for way in [20, 60, 150] {
                for picture in [75_000, 200_000] {
                    let (average, most, share) = on(Line { kbps, way, picture, ..Line::default() });
                    println!("{kbps} kbit/s, {way} ms, behind {picture} bytes: {average} ms more, {most} for 95 of 100, {share} %");
                    assert!(share >= 70, "{share} % at {kbps} kbit/s, {way} ms, behind {picture} bytes");
                    assert!(average <= 300 && most <= 550, "{average} and {most} ms at {kbps} kbit/s, {way} ms, behind {picture} bytes");
                }
            }
        }
    }

    /// What is on the line then has to pass, but the old large window must not fill it a second time. That it also
    /// falls while the line is being emptied for a new stretch must cost no more.
    #[test]
    fn a_line_that_falls_is_not_filled_a_second_time() {
        for (kbps, to, way, limit) in [(20_000, 1_000, 60, 6_000), (50_000, 2_000, 150, 12_000)] {
            // The moment moves over a whole stretch.
            let late = (0..60).map(|n| (n, play(Line { kbps, way, falls: (62_000 + n * 500, to), ..Line::default() }).late));
            let (n, late) = late.max_by_key(|(_, late)| *late).unwrap();
            println!("{kbps} to {to} kbit/s, {way} ms: over 1.5 s late for {late} ms at most, when it falls at {} ms", 62_000 + n * 500);
            assert!(late <= limit, "{late} ms from {kbps} to {to} kbit/s, {way} ms, at {} ms", 62_000 + n * 500);
        }
    }

    #[test]
    fn many_small_files_do_not_fill_the_line_for_the_next_big_one() {
        const MIXES: [(&str, &[(u64, u64)]); 6] = [
            ("100 of 5 KB", &[(100, 5_000)]),
            ("400 of 5 KB", &[(400, 5_000)]),
            ("1,000 of 5 KB", &[(1_000, 5_000)]),
            ("400 of 8 KB", &[(400, 8_000)]),
            ("a big one, then 400 of 5 KB", &[(1, 5_000_000), (400, 5_000)]),
            ("400 of 5 KB and a big one, twice", &[(400, 5_000), (1, 3_000_000), (400, 5_000)]),
        ];
        for kbps in [1_000, 4_000] {
            for (name, files) in MIXES {
                let (average, most, longest) = waits(Line { kbps, way: 60, files, ..Line::default() });
                println!("{kbps} kbit/s, {name}, then a big one: {average} ms more, {most} for 95 of 100, {longest} at most");
                assert!(longest <= 1_000, "{longest} ms at {kbps} kbit/s after {name}");
            }
        }
    }
}
