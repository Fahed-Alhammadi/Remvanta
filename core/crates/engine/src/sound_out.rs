//! The computer's sound as packets for the tunnel: Opus, 20 ms in each (`contracts/control.md`).
//! On WebRTC libwebrtc does this itself.
//!
//! A packet's number is its place in time: one for every 20 ms since the tunnel's first. What is
//! left out keeps its number: silence, what the computer could not record, and packets that had to
//! wait too long. So the page always knows when a packet has to be heard.

use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use opus::{Application, Bitrate, Channels};

use crate::audio::{CHANNELS, PIECE, RATE};

/// The time in one packet, and its samples: both channels together.
const TIME: Duration = Duration::from_millis(20);
const SAMPLES: usize = 2 * PIECE;
const BITS_A_SECOND: i32 = 128_000;
/// The longest packet of 20 ms that Opus makes.
const LONGEST: usize = 1276;
/// How far the numbers may be behind the clock before they catch up. A sound card hands its sound over
/// in lumps, some of them long.
const BEHIND: Duration = Duration::from_millis(100);
/// So many packets of silence are sent before the rest is left out.
const SILENT: u32 = 10;

/// Which number the next packet has. It lives as long as the tunnel, over all moves away and back.
#[derive(Default)]
pub struct Numbers {
    last: u32,
    /// When the first one began.
    began: Option<Instant>,
    /// When the last piece came, and for how long the sound was enough that had come by then.
    heard: Option<Instant>,
    stored: Duration,
}

impl Numbers {
    /// A piece of 10 ms came. Gives for how long there was no sound before it, when that is a pause:
    /// not only a sound card that hands over a lump and then nothing until the next one.
    fn piece(&mut self, now: Instant) -> Option<Duration> {
        let since = now.saturating_duration_since(*self.heard.get_or_insert(now));
        self.heard = Some(now);
        let missing = since.saturating_sub(self.stored);
        // It runs out a hundredth faster than it is, so that a card that runs a little fast stores nothing up.
        self.stored = self.stored.saturating_sub(since + since / 100) + TIME / 2;
        (missing > BEHIND).then_some(missing)
    }

    /// The number of a packet that begins now, after such a pause or none, and whether it follows the
    /// one before.
    fn next(&mut self, now: Instant, pause: Option<Duration>) -> (u32, bool) {
        let packets = |time: Duration| u32::try_from(time.as_millis() / TIME.as_millis()).unwrap_or(u32::MAX);
        let place = packets(now.saturating_duration_since(*self.began.get_or_insert(now)));
        let follows = pause.is_none() && place.saturating_sub(self.last) <= packets(BEHIND);
        // The numbers of a fast card are ahead of the clock. The pause is as long as it was all the same.
        let before = if follows { self.last } else { place.max(self.last.saturating_add(packets(pause.unwrap_or_default()))) };
        self.last = before.saturating_add(1);
        (self.last, follows)
    }
}

/// Makes packets of 20 ms from pieces of 10 ms.
pub struct Packets {
    encoder: opus::Encoder,
    samples: Vec<i16>,
    /// The number of the packet that is being filled.
    n: u32,
    /// How many packets of silence came one after the other.
    silent: u32,
    /// It was written down that the encoder failed.
    failed: bool,
}

impl Packets {
    pub fn new() -> Result<Packets> {
        let encoder = || {
            let mut encoder = opus::Encoder::new(RATE, Channels::Stereo, Application::Audio)?;
            encoder.set_bitrate(Bitrate::Bits(BITS_A_SECOND))?;
            opus::Result::Ok(encoder)
        };
        const { assert!(CHANNELS == 2) };
        let encoder = encoder().map_err(|e| anyhow!("the sound encoder: {e}"))?;
        Ok(Packets { encoder, samples: Vec::with_capacity(SAMPLES), n: 0, silent: 0, failed: false })
    }

    /// Takes 10 ms. Gives a packet, its number in front, when one is full and is to be sent.
    pub fn take(&mut self, piece: &[i16], numbers: &mut Numbers, now: Instant) -> Option<Vec<u8>> {
        let pause = numbers.piece(now);
        if pause.is_some() {
            // Half a packet from before it: its place is long over.
            self.samples.clear();
        }
        if self.samples.is_empty() {
            let follows;
            (self.n, follows) = numbers.next(now, pause);
            if !follows {
                self.afresh();
            }
        }
        self.samples.extend_from_slice(piece);
        if self.samples.len() < SAMPLES {
            return None;
        }
        self.silent = if self.samples.iter().all(|sample| *sample == 0) { self.silent.saturating_add(1) } else { 0 };
        let mut packet = vec![0; 4 + LONGEST];
        packet[..4].copy_from_slice(&self.n.to_be_bytes());
        let made = if self.silent > SILENT {
            self.afresh();
            None
        } else {
            match self.encoder.encode(&self.samples[..SAMPLES], &mut packet[4..]) {
                Ok(made) => Some(made),
                Err(error) => {
                    if !std::mem::replace(&mut self.failed, true) {
                        log!("the sound encoder failed: {error}");
                    }
                    self.afresh();
                    None
                }
            }
        };
        self.samples.clear();
        packet.truncate(4 + made?);
        Some(packet)
    }

    /// The next packet does not build on those before it, as the page does not have the last of them.
    fn afresh(&mut self) {
        let _ = self.encoder.reset_state();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use libwebrtc::prelude::PeerConnectionFactory;

    use super::*;
    use crate::{
        audio::{self, AudioMode, Recording},
        rtc::{Emit, Peer, RtcEvent},
    };

    /// What an Opus decoder makes of packets that follow one another.
    fn decoded(packets: &[Vec<u8>]) -> Vec<i16> {
        let mut decoder = opus::Decoder::new(RATE, Channels::Stereo).unwrap();
        let decode = |packet: &Vec<u8>| {
            let mut out = vec![0; SAMPLES];
            assert_eq!(decoder.decode(&packet[4..], &mut out, false).unwrap(), SAMPLES / 2);
            out
        };
        packets.iter().flat_map(decode).collect()
    }

    /// 10 ms of a tone of 440 Hz, the `n`th.
    fn tone(n: usize) -> Vec<i16> {
        let at = |frame: usize| ((frame as f64 * std::f64::consts::TAU * 440.0 / f64::from(RATE)).sin() * 8000.0) as i16;
        (n * PIECE / 2..(n + 1) * PIECE / 2).flat_map(|frame| [at(frame), at(frame)]).collect()
    }

    fn number(packet: &[u8]) -> u32 {
        u32::from_be_bytes(packet[..4].try_into().unwrap())
    }

    /// Hands over pieces, each at its time in ms. Gives the packets.
    fn made(pieces: impl IntoIterator<Item = (u64, Vec<i16>)>) -> Vec<Vec<u8>> {
        let (mut packets, mut numbers, began) = (Packets::new().unwrap(), Numbers::default(), Instant::now());
        pieces.into_iter().filter_map(|(ms, piece)| packets.take(&piece, &mut numbers, began + Duration::from_millis(ms))).collect()
    }

    #[test]
    fn a_tone_keeps_its_pitch_and_its_rate() {
        let packets = made((0..200).map(|n| (n as u64 * 10, tone(n))));
        assert_eq!(packets.iter().map(|p| number(p)).collect::<Vec<_>>(), (1..=100).collect::<Vec<_>>());
        let kbps = packets.iter().map(|p| p.len() - 4).sum::<usize>() * 8 / 2000;
        assert!((90..=150).contains(&kbps), "{kbps} kbit/s");
        let heard = audio::measure(&decoded(&packets)[SAMPLES..]);
        assert!(heard.playing && (438..=442).contains(&heard.hertz), "{heard:?}");
    }

    #[test]
    fn a_number_is_a_place_in_time() {
        // Nothing is recorded for a second, as on Windows when nothing plays.
        let packets = made((0..10).map(|n| (n * 10, tone(n as usize))).chain((0..4).map(|n| (1100 + n * 10, tone(n as usize)))));
        assert_eq!(packets.iter().map(|p| number(p)).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 56, 57]);
        // Lumps of 80 ms are not taken for a gap, and neither is a card that runs a little fast.
        let packets = made((0..400).map(|n| (n / 8 * 79, tone(n as usize))));
        assert_eq!(packets.iter().map(|p| number(p)).collect::<Vec<_>>(), (1..=200).collect::<Vec<_>>());
    }

    #[test]
    fn a_half_packet_is_not_filled_up_after_a_pause() {
        for (pause, next) in [(200, 61), (1000, 101)] {
            // 101 pieces: the last one begins packet 51.
            let packets =
                made((0..101).map(|n| (n * 10, tone(n as usize))).chain((0..4).map(|n| (1000 + pause + n * 10, tone(n as usize)))));
            let numbers: Vec<_> = packets.iter().map(|p| number(p)).collect();
            assert_eq!(numbers, (1..=50).chain([next, next + 1]).collect::<Vec<_>>(), "{pause} ms");
        }
    }

    #[test]
    fn lumps_of_half_a_second_are_no_pauses() {
        // As on Linux, and with a half packet at the end of each.
        let packets = made((0..510).map(|n| (n / 51 * 510, tone(n as usize))));
        assert_eq!(packets.iter().map(|p| number(p)).collect::<Vec<_>>(), (1..=255).collect::<Vec<_>>());
        // Then nothing plays for a second.
        let after = (0..4).map(|n| (9 * 510 + 1510 + n * 10, tone(n as usize)));
        let packets = made((0..510).map(|n| (n / 51 * 510, tone(n as usize))).chain(after));
        assert_eq!(packets[255..].iter().map(|p| number(p)).collect::<Vec<_>>(), [306, 307]);
    }

    #[test]
    fn a_pause_is_as_long_as_it_was_also_after_an_hour_with_a_fast_card() {
        let (mut packets, mut numbers, began) = (Packets::new().unwrap(), Numbers::default(), Instant::now());
        // Twenty minutes with 300 of a million too fast are as much as an hour with 100. Silence has its
        // numbers, too, and is not encoded.
        let pieces = 120_000;
        for n in 0..pieces {
            packets.take(&[0; PIECE], &mut numbers, began + Duration::from_micros(n * 9997));
        }
        let goes_on = began + Duration::from_micros((pieces - 1) * 9997) + Duration::from_millis(400);
        packets.take(&tone(0), &mut numbers, goes_on);
        let packet = packets.take(&tone(1), &mut numbers, goes_on + Duration::from_millis(10)).unwrap();
        assert_eq!(number(&packet), 60_000 + 20);
    }

    #[test]
    fn silence_is_left_out_and_keeps_its_numbers() {
        let piece = |n: usize| if (100..200).contains(&n) { vec![0; PIECE] } else { tone(n) };
        let packets = made((0..240).map(|n| (n as u64 * 10, piece(n))));
        let numbers: Vec<_> = packets.iter().map(|p| number(p)).collect();
        assert_eq!(numbers, (1..=60).chain(101..=120).collect::<Vec<_>>());
    }

    /// libwebrtc has Opus inside as well, and one of the two copies serves both.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn runs_beside_libwebrtc() {
        let factory = PeerConnectionFactory::default();
        let (mut ends, mut ears) = (Vec::new(), Vec::new());
        for _ in 0..2 {
            let (tell, told) = tokio::sync::mpsc::unbounded_channel();
            ends.push(Arc::new(move |event| drop(tell.send(event))) as Emit);
            ears.push(told);
        }
        let host = Peer::host(&factory, &[], &ends[0], false, false, true).unwrap();
        let controller = Peer::controller(&factory, &[], &ends[1], uuid::Uuid::nil(), None).unwrap();
        let answer = controller.answer(&host.offer().await.unwrap()).await.unwrap();
        host.accept_answer(&answer).await.unwrap();
        let _webrtc = Recording::start(AudioMode::Tone, host.sound().unwrap(), |ok| assert!(ok));

        let made: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let (keep, mut packets, mut numbers) = (made.clone(), Packets::new().unwrap(), Numbers::default());
        let sink = Box::new(move |piece: &[i16]| keep.lock().unwrap().extend(packets.take(piece, &mut numbers, Instant::now())));
        let _ours = Recording::start(AudioMode::Tone, sink, |ok| assert!(ok));

        let (mut host_ear, mut ear) = (ears.remove(0), ears.remove(0));
        let mut heard = 0;
        let listen = async {
            while heard < 3 {
                tokio::select! {
                    Some(event) = host_ear.recv() => if let RtcEvent::Ice(ice) = event {
                        controller.add_candidate(&ice).await.unwrap();
                    },
                    Some(event) = ear.recv() => match event {
                        RtcEvent::Ice(ice) => host.add_candidate(&ice).await.unwrap(),
                        RtcEvent::Heard(sound) if sound.playing && (435..=445).contains(&sound.hertz) => heard += 1,
                        _ => {}
                    },
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(20), listen).await.expect("the tone over WebRTC");
        let ours = audio::measure(&decoded(&made.lock().unwrap())[SAMPLES..]);
        assert!(ours.playing && (438..=442).contains(&ours.hertz), "{ours:?}");
    }
}
