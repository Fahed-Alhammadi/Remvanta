//! The core's own H.264 encoder, for pictures that do not go through WebRTC: libwebrtc
//! encodes inside its connections and hands nothing out. It is Cisco's OpenH264, the same on
//! all systems, and can run while libwebrtc encodes too.

use std::time::Instant;

use anyhow::{Result, anyhow, ensure};
use libwebrtc::prelude::{I420Buffer, VideoBuffer};
use openh264::{
    OpenH264API, Timestamp,
    encoder::{BitRate, Complexity, EncoderConfig, FrameRate, FrameType, Profile, RateControlMode, UsageType, VuiConfig},
    formats::YUVSlices,
};
use openh264_sys2::{
    ENCODER_OPTION, ENCODER_OPTION_BITRATE, ENCODER_OPTION_FRAME_RATE, ENCODER_OPTION_MAX_BITRATE, ENCODER_OPTION_TRACE_LEVEL,
    SBitrateInfo, SPATIAL_LAYER_0, WELS_LOG_QUIET,
};

/// The bitrate until `set_kbps` says another one.
const START_KBPS: u32 = 6_000;
/// What H.264 allows at its highest level that the library knows (5.2).
const MOST_KBPS: u32 = 240_000;

/// The pictures a second among which the bitrate is shared out, at most and at least. The library
/// lets a whole picture have four shares. So with 20 it takes the line for 200 ms at most, unless it
/// cannot be made that small. (With 10 it was 400 ms, seen in heavy motion, which is all whole.)
const MOST_HZ: f32 = 30.0;
const FEWEST_HZ: f32 = 20.0;

/// The longest slice of a picture, in bytes. The library shares a picture out among its threads only when it
/// is in slices, and then a full screen of film takes less than half the time.
const LONGEST_SLICE: u32 = 60_000;

/// Encodes pictures of one size. For another size, make a new one.
pub struct Encoder {
    /// Made with the first picture, so that it starts with the bitrate wanted then.
    inner: Option<openh264::encoder::Encoder>,
    width: u32,
    height: u32,
    kbps: u32,
    /// When the first and the newest picture came.
    began: Option<Instant>,
    last: Option<Instant>,
    /// The seconds between two pictures of late.
    apart: f32,
    /// The pictures a second the library was told. None when it refused a number: that is said
    /// once, and it is not asked again.
    hz: Option<f32>,
}

/// One encoded picture.
pub struct Encoded {
    /// H.264 in the Annex B form: each part begins with a start code.
    pub data: Vec<u8>,
    /// It can be shown without any picture before it (IDR, with the stream's description).
    pub whole: bool,
}

impl Encoder {
    /// H.264 has only even sizes here: an odd last row or column is left out.
    pub fn new(width: u32, height: u32) -> Result<Encoder> {
        let (short, long) = (width.min(height), width.max(height));
        ensure!((16..=2160).contains(&short) && long <= 3840, "no pictures of {width} x {height} can be encoded");
        Ok(Encoder { inner: None, width, height, kbps: START_KBPS, began: None, last: None, apart: 1.0 / MOST_HZ, hz: Some(MOST_HZ) })
    }

    /// Encodes the next picture, taken at `now`. It is a whole one when it is the first or when
    /// `whole` asks for it, and may be one at any time: the encoder does that when the scene
    /// changes. None when the encoder left the picture out. The times say among how many pictures
    /// the bitrate is shared out: when fewer come, each gets more of it.
    pub fn encode(&mut self, picture: &I420Buffer, whole: bool, now: Instant) -> Result<Option<Encoded>> {
        let (width, height) = (picture.width(), picture.height());
        ensure!(
            (width, height) == (self.width, self.height),
            "a picture of {width} x {height} for an encoder of {} x {}",
            self.width,
            self.height
        );
        let began = *self.began.get_or_insert(now);
        let hz = self.pictures_a_second(now);
        let first = self.inner.is_none();
        let inner = match &mut self.inner {
            Some(inner) => inner,
            none => none.insert(open(self.kbps)?),
        };
        // The library shares out by a fixed number, whatever the times of the pictures say. It
        // takes no option before its first picture, and is not bothered with every small change.
        if !first && self.hz.is_some_and(|told| (hz / told - 1.0).abs() > 0.1) {
            self.hz = set_hz(inner, hz).then_some(hz);
            if self.hz.is_none() {
                log!("the video encoder refused {hz} pictures a second");
            }
        }
        if whole {
            inner.force_intra_frame();
        }
        let (width, height) = (width as usize & !1, height as usize & !1);
        let (stride_y, stride_u, stride_v) = picture.strides();
        let strides = (stride_y as usize, stride_u as usize, stride_v as usize);
        let (y, u, v) = picture.data();
        let planes = (&y[..height * strides.0], &u[..height / 2 * strides.1], &v[..height / 2 * strides.2]);
        let time = Timestamp::from_millis(now.saturating_duration_since(began).as_millis() as u64);
        let encoded = inner
            .encode_at(&YUVSlices::new(planes, (width, height), strides), time)
            .map(|encoded| Encoded { data: encoded.to_vec(), whole: encoded.frame_type() == FrameType::IDR });
        match encoded {
            Ok(encoded) => Ok((!encoded.data.is_empty()).then_some(encoded)),
            Err(e) => {
                if first {
                    self.inner = None; // It never started, so the next picture tries again from nothing.
                }
                Err(anyhow!("encoding a picture: {e}"))
            }
        }
    }

    /// Among how many pictures a second the bitrate is shared out: twice as many as came of late.
    /// `Pace` waits longer after a bigger picture. If each got all that its time is worth, the
    /// pictures would become bigger and fewer, down to the fewest, on a line that carries 30.
    fn pictures_a_second(&mut self, now: Instant) -> f32 {
        if let Some(last) = self.last.replace(now) {
            let apart = now.saturating_duration_since(last).as_secs_f32().clamp(1.0 / MOST_HZ, 2.0 / FEWEST_HZ);
            self.apart += (apart - self.apart) / 4.0;
        }
        (2.0 / self.apart).min(MOST_HZ)
    }

    /// Changes the bitrate from the next picture on, without a new whole picture. The encoder
    /// only aims for it, within the narrow range of quality it uses for screens: a screen that
    /// changes a lot takes several times more than a low bitrate.
    pub fn set_kbps(&mut self, kbps: u32) {
        let kbps = kbps.clamp(1, MOST_KBPS);
        let Some(inner) = &mut self.inner else {
            self.kbps = kbps;
            return;
        };
        // The library refuses a bitrate above its limit, so the limit goes up first and down last.
        let order = if kbps > self.kbps {
            [ENCODER_OPTION_MAX_BITRATE, ENCODER_OPTION_BITRATE]
        } else {
            [ENCODER_OPTION_BITRATE, ENCODER_OPTION_MAX_BITRATE]
        };
        if order.into_iter().all(|option| set_bitrate(inner, option, kbps)) {
            self.kbps = kbps;
        } else {
            log!("the video encoder refused {kbps} kbit/s");
        }
    }
}

fn open(kbps: u32) -> Result<openh264::encoder::Encoder> {
    // 1920 x 1080 in less than 33 ms on all three systems, tried on 2026-12-28.
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(kbps * 1000))
        .max_frame_rate(FrameRate::from_hz(MOST_HZ))
        .usage_type(UsageType::ScreenContentRealTime)
        .rate_control_mode(RateControlMode::Bitrate)
        .skip_frames(false)
        .complexity(Complexity::Low)
        .num_threads(4)
        .max_slice_len(LONGEST_SLICE)
        .profile(Profile::Baseline)
        // What libyuv's `argb_to_i420` makes. Without a word a browser may take it for BT.709.
        .vui(VuiConfig::bt601());
    let mut encoder =
        openh264::encoder::Encoder::with_api_config(OpenH264API::from_source(), config).map_err(|e| anyhow!("the video encoder: {e}"))?;
    // The crate silences the library only after its start, which already writes warnings to stderr.
    let mut quiet = WELS_LOG_QUIET;
    // SAFETY: the option reads one number during the call and keeps no pointer to it.
    ensure!(
        unsafe { encoder.raw_api().set_option(ENCODER_OPTION_TRACE_LEVEL, (&raw mut quiet).cast()) } == 0,
        "the video encoder cannot be silenced"
    );
    Ok(encoder)
}

fn set_hz(encoder: &mut openh264::encoder::Encoder, mut hz: f32) -> bool {
    // SAFETY: the option reads one number during the call and keeps no pointer to it. The crate
    // looks at its own copy only when it starts the library.
    unsafe { encoder.raw_api().set_option(ENCODER_OPTION_FRAME_RATE, (&raw mut hz).cast()) == 0 }
}

fn set_bitrate(encoder: &mut openh264::encoder::Encoder, option: ENCODER_OPTION, kbps: u32) -> bool {
    let mut info = SBitrateInfo { iLayer: SPATIAL_LAYER_0, iBitrate: (kbps * 1000) as i32 };
    // SAFETY: both options read one SBitrateInfo during the call and keep no pointer to it.
    // Nothing the crate relies on is changed.
    unsafe { encoder.raw_api().set_option(option, (&raw mut info).cast()) == 0 }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };

    use libwebrtc::{prelude::PeerConnectionFactory, stats::RtcStats};
    use openh264::{decoder::Decoder, formats::YUVSource, nal_units};
    use remvanta_protocol::wire;

    use super::*;
    use crate::{
        capture::{Pattern, Sharing},
        rtc::{Emit, Peer, RtcEvent},
        tunnel::Path,
    };

    /// The time between two pictures at 30 a second.
    const STEP: Duration = Duration::from_micros(33_333);

    fn pattern_encoder() -> Encoder {
        Encoder::new(Pattern::WIDTH as u32, Pattern::HEIGHT as u32).unwrap()
    }

    /// The kinds of the units in a picture: 7 and 8 describe the stream (SPS, PPS), 5 is a
    /// part of a whole picture (IDR), 1 a part of any other.
    fn kinds(data: &[u8]) -> Vec<u8> {
        nal_units(data).map(|unit| unit[unit.iter().position(|byte| *byte == 1).unwrap() + 1] & 0x1f).collect()
    }

    /// How far a plane is from the original, on average for each point.
    fn difference(original: &[u8], original_stride: usize, seen: &[u8], seen_stride: usize, width: usize, height: usize) -> f64 {
        let mut sum = 0u64;
        for row in 0..height {
            let (a, b) = (&original[row * original_stride..][..width], &seen[row * seen_stride..][..width]);
            sum += a.iter().zip(b).map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>();
        }
        sum as f64 / (width * height) as f64
    }

    /// Decodes one picture and checks that it is `width` x `height` and looks like the original.
    fn assert_shows(decoder: &mut Decoder, encoded: &Encoded, original: &I420Buffer, width: usize, height: usize) {
        let seen = decoder.decode(&encoded.data).unwrap().expect("a picture");
        assert_eq!(seen.dimensions(), (width, height));
        let (y, u, v) = original.data();
        let (stride_y, stride_u, stride_v) = original.strides();
        let (seen_y, seen_u, seen_v) = seen.strides();
        for (name, difference) in [
            ("Y", difference(y, stride_y as usize, seen.y(), seen_y, width, height)),
            ("U", difference(u, stride_u as usize, seen.u(), seen_u, width / 2, height / 2)),
            ("V", difference(v, stride_v as usize, seen.v(), seen_v, width / 2, height / 2)),
        ] {
            assert!(difference < 4.0, "{name} is {difference} away from the original");
        }
    }

    /// Faint noise, of which the upper quarter is new each time. (With more, the encoder takes it
    /// for another scene and makes a whole picture by itself.)
    fn busy(width: u32, height: u32, tick: u32) -> I420Buffer {
        let mut picture = I420Buffer::new_black(width, height);
        let (y, _, _) = picture.data_mut();
        let (new, same) = y.split_at_mut((width * (height / 4)) as usize);
        noise(new, tick + 1);
        noise(same, 0);
        picture
    }

    fn noise(y: &mut [u8], seed: u32) {
        let mut state = seed.wrapping_mul(0x9e37_79b9) | 1;
        for block in y.chunks_mut(4) {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            block.fill(112 + state as u8 % 32);
        }
    }

    #[test]
    fn first_picture_is_whole_and_decodes() {
        let (mut encoder, mut pattern, mut decoder) = (pattern_encoder(), Pattern::new(), Decoder::new().unwrap());
        let began = Instant::now();
        for number in 0..3 {
            let picture = pattern.next();
            let encoded = encoder.encode(&picture, false, began + number * STEP).unwrap().expect("a picture");
            assert_eq!(encoded.whole, number == 0);
            let kinds = kinds(&encoded.data);
            for kind in [7, 8, 5] {
                assert_eq!(kinds.contains(&kind), number == 0, "picture {number} holds {kinds:?}");
            }
            assert_shows(&mut decoder, &encoded, &picture, Pattern::WIDTH, Pattern::HEIGHT);
        }
    }

    /// Else one thread does all the work, and full motion is slower than the pictures come.
    #[test]
    fn a_large_picture_is_shared_out_among_threads() {
        for (width, height) in [(1920, 1080), (3840, 2160)] {
            let mut encoder = Encoder::new(width, height).unwrap();
            encoder.set_kbps(MOST_KBPS);
            let picture = busy(width, height, 1);
            let encoded = encoder.encode(&picture, false, Instant::now()).unwrap().expect("a picture");
            let slices = kinds(&encoded.data).into_iter().filter(|kind| *kind == 5).count();
            assert!(slices >= 4, "{slices} slices in {} bytes", encoded.data.len());
            assert_shows(&mut Decoder::new().unwrap(), &encoded, &picture, width as usize, height as usize);
        }
    }

    #[test]
    fn a_whole_picture_on_request() {
        let (mut encoder, mut pattern, began) = (pattern_encoder(), Pattern::new(), Instant::now());
        for number in 1..=12 {
            let picture = pattern.next();
            let encoded = encoder.encode(&picture, number == 10, began + number * STEP).unwrap().expect("a picture");
            assert_eq!(encoded.whole, number == 1 || number == 10, "picture {number}");
            if number == 10 {
                // Someone who comes now needs nothing from before.
                assert_shows(&mut Decoder::new().unwrap(), &encoded, &picture, Pattern::WIDTH, Pattern::HEIGHT);
            }
        }
    }

    #[test]
    fn the_bitrate_can_change_without_a_whole_picture() {
        const PICTURES: u32 = 30;
        let (mut tick, began) = (0, Instant::now());
        let mut bytes = |encoder: &mut Encoder| {
            let mut sum = 0;
            for _ in 0..PICTURES {
                let encoded = encoder.encode(&busy(640, 480, tick), false, began + tick * STEP).unwrap().expect("a picture");
                assert_eq!(encoded.whole, tick == 0, "picture {tick}");
                tick += 1;
                sum += encoded.data.len();
            }
            sum
        };
        let mut encoder = Encoder::new(640, 480).unwrap();
        encoder.set_kbps(1_000); // before the first picture
        let low = bytes(&mut encoder);
        encoder.set_kbps(30_000);
        let high = bytes(&mut encoder);
        encoder.set_kbps(1_000);
        let low_again = bytes(&mut encoder);
        assert!(2 * high > 3 * low && 2 * high > 3 * low_again, "{low}, {high}, {low_again} bytes");
    }

    /// The library writes warnings of its own to stderr. A released app must not.
    #[test]
    fn nothing_is_written_to_stderr() {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["encode::tests::the_bitrate_can_change_without_a_whole_picture", "--exact", "--nocapture"])
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&run.stdout).contains("1 passed"));
        assert_eq!(String::from_utf8_lossy(&run.stderr), "");
    }

    #[test]
    fn an_odd_size_loses_its_last_row_and_column() {
        let picture = busy(641, 479, 1);
        let mut encoder = Encoder::new(641, 479).unwrap();
        encoder.set_kbps(100_000); // Noise needs many bits to look like itself.
        let encoded = encoder.encode(&picture, false, Instant::now()).unwrap().expect("a picture");
        assert_shows(&mut Decoder::new().unwrap(), &encoded, &picture, 640, 478);
    }

    /// The bytes of 40 pictures that come `apart`, without the first ones, while the rate settles.
    fn bytes_when(apart: Duration) -> usize {
        let (mut encoder, began) = (Encoder::new(640, 480).unwrap(), Instant::now());
        encoder.set_kbps(1_000);
        let sizes: Vec<_> = (0..50)
            .map(|tick| encoder.encode(&busy(640, 480, tick), false, began + tick * apart).unwrap().expect("a picture").data.len())
            .collect();
        sizes[10..].iter().sum()
    }

    #[test]
    fn fewer_pictures_a_second_get_more_bits_each() {
        let (many, few) = (bytes_when(STEP), bytes_when(6 * STEP));
        assert!(3 * few > 4 * many, "{many} bytes at 30 a second, {few} bytes at 5");
    }

    /// Heavy motion comes as whole pictures, a few a second. One must not hold the line for long.
    #[test]
    fn whole_pictures_that_come_slowly_do_not_become_big() {
        let (mut encoder, began) = (Encoder::new(640, 480).unwrap(), Instant::now());
        encoder.set_kbps(1_000);
        let sizes: Vec<_> = (0..30)
            .map(|tick| encoder.encode(&busy(640, 480, tick), true, began + tick * 6 * STEP).unwrap().expect("a picture").data.len())
            .collect();
        let ms = sizes[10..].iter().sum::<usize>() * 8 / 20 / 1_000;
        assert!(ms < 250, "a whole picture needs {ms} ms of the line");
    }

    #[test]
    fn a_refused_number_of_pictures_is_said_once() {
        const INSIDE: &str = "REMVANTA_TEST_REFUSED_HZ";
        if std::env::var_os(INSIDE).is_none() {
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["encode::tests::a_refused_number_of_pictures_is_said_once", "--exact", "--nocapture"])
                .env(INSIDE, "1")
                .output()
                .unwrap();
            assert!(String::from_utf8_lossy(&run.stdout).contains("1 passed"));
            let said = String::from_utf8_lossy(&run.stderr);
            assert_eq!(said.matches("pictures a second").count(), 1, "{said}");
            return;
        }
        let (mut encoder, began) = (Encoder::new(640, 480).unwrap(), Instant::now());
        for number in 0..10 {
            encoder.encode(&busy(640, 480, number), false, began + number * 6 * STEP).unwrap();
            // The library refuses every option until it had a picture.
            encoder.inner = Some(open(START_KBPS).unwrap());
        }
    }

    #[test]
    fn a_refused_bitrate_is_not_kept() {
        let mut encoder = Encoder::new(640, 480).unwrap();
        // The library refuses every option until it had a picture.
        encoder.inner = Some(open(START_KBPS).unwrap());
        encoder.set_kbps(1_000);
        assert_eq!(encoder.kbps, START_KBPS);
        encoder.encode(&busy(640, 480, 0), false, Instant::now()).unwrap();
        encoder.set_kbps(1_000);
        assert_eq!(encoder.kbps, 1_000);
    }

    #[test]
    fn a_first_picture_that_fails_leaves_no_half_made_encoder() {
        let mut encoder = Encoder::new(640, 480).unwrap();
        encoder.kbps = 0; // The library does not start with that.
        assert!(encoder.encode(&busy(640, 480, 0), false, Instant::now()).is_err());
        assert!(encoder.inner.is_none());
        encoder.set_kbps(1_000);
        assert!(encoder.encode(&busy(640, 480, 0), false, Instant::now()).unwrap().expect("a picture").whole);
    }

    /// Reads the numbers in the description of a stream.
    struct Bits(Vec<bool>, usize);

    impl Bits {
        fn new(unit: &[u8]) -> Bits {
            // A 3 after two zeros is only there so that no start code appears inside.
            let mut zeros = 0;
            let mut bits = Vec::new();
            for &byte in unit {
                if zeros >= 2 && byte == 3 {
                    zeros = 0;
                    continue;
                }
                zeros = if byte == 0 { zeros + 1 } else { 0 };
                bits.extend((0..8).rev().map(|bit| byte >> bit & 1 == 1));
            }
            Bits(bits, 0)
        }

        fn fixed(&mut self, count: usize) -> u32 {
            self.1 += count;
            self.0[self.1 - count..self.1].iter().fold(0, |number, bit| number << 1 | u32::from(*bit))
        }

        /// A number of any length (Exp-Golomb, `ue(v)` in the standard).
        fn number(&mut self) -> u32 {
            let zeros = self.0[self.1..].iter().take_while(|bit| !**bit).count();
            self.1 += zeros;
            self.fixed(zeros + 1) - 1
        }
    }

    /// Without this a browser guesses, and may take BT.709.
    #[test]
    fn the_stream_says_its_colours() {
        let encoded = Encoder::new(640, 480).unwrap().encode(&busy(640, 480, 0), false, Instant::now()).unwrap().expect("a picture");
        let sps = nal_units(&encoded.data).find(|unit| kinds(unit) == [7]).expect("the stream's description");
        let start = sps.iter().position(|byte| *byte == 1).unwrap() + 2;
        let mut sps = Bits::new(&sps[start..]); // H.264, 7.3.2.1.1
        assert_eq!(sps.fixed(8), 66, "baseline, which has no more fields at the start");
        sps.fixed(16);
        sps.number(); // its id
        sps.number(); // the length of a picture's number
        assert_eq!(sps.number(), 2, "the way of ordering pictures that has no more numbers");
        sps.number(); // reference pictures
        sps.fixed(1);
        assert_eq!((sps.number(), sps.number()), (39, 29), "640 x 480 in blocks of 16, less one");
        assert_eq!(sps.fixed(1), 1, "whole pictures, not half ones");
        sps.fixed(1);
        assert_eq!(sps.fixed(1), 0, "nothing cut off at the edges");
        assert_eq!(sps.fixed(1), 1, "more about the picture follows"); // E.1.1
        assert_eq!(sps.fixed(2), 0, "nothing about the shape of a point or about the edges");
        assert_eq!(sps.fixed(1), 1, "the colours follow");
        sps.fixed(3);
        assert_eq!(sps.fixed(1), 0, "limited range");
        assert_eq!(sps.fixed(1), 1);
        assert_eq!([sps.fixed(8), sps.fixed(8), sps.fixed(8)], [6, 6, 6], "BT.601");
    }

    #[test]
    fn a_size_it_cannot_do_is_an_error() {
        assert!(Encoder::new(15, 480).is_err());
        assert!(Encoder::new(640, 15).is_err());
        assert!(Encoder::new(3842, 2160).is_err());
        assert!(Encoder::new(2162, 2162).is_err());
        assert!(Encoder::new(2160, 3840).is_ok());
        // A picture of another size than the encoder was made for.
        assert!(Encoder::new(640, 480).unwrap().encode(&busy(480, 640, 1), false, Instant::now()).is_err());
    }

    /// Two connections in this process, one sending the drawn picture to the other. As in a session, it gets its
    /// pictures once they are connected. `held`: for how long neither hears where the other is.
    async fn loopback(factory: &PeerConnectionFactory, sink: crate::FrameSink, held: Duration) -> (Peer, Peer, Sharing) {
        let candidates: [Arc<Mutex<Vec<wire::RtcIce>>>; 2] = Default::default();
        let emits = candidates.clone().map(|list| -> Emit {
            Arc::new(move |event| {
                if let RtcEvent::Ice(ice) = event {
                    list.lock().unwrap().push(ice);
                }
            })
        });
        let host = Peer::host(factory, &[], &emits[0], false, false, false).unwrap();
        let controller = Peer::controller(factory, &[], &emits[1], uuid::Uuid::nil(), Some(sink)).unwrap();
        let answer = controller.answer(&host.offer().await.unwrap()).await.unwrap();
        host.accept_answer(&answer).await.unwrap();
        let sharing = Sharing::start(true, |_| {});
        tokio::time::sleep(held).await;
        // The candidates keep coming for a while.
        let give = async {
            loop {
                for (list, to) in candidates.iter().zip([&controller, &host]) {
                    let new = std::mem::take(&mut *list.lock().unwrap());
                    for ice in new {
                        to.add_candidate(&ice).await.unwrap();
                    }
                }
                if host.pc.connection_state() == libwebrtc::prelude::PeerConnectionState::Connected {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), give).await.expect("the two connect");
        sharing.takers.set(Path::Rtc, true, || host.pictures());
        (host, controller, sharing)
    }

    /// All encoders of a process share the threads of the library. One that closed while another was open could free what
    /// a thread still wrote to, and the program ended now and then (seen in CI on 2026-12-30, core/vendor/README.md).
    #[test]
    fn one_closes_while_another_goes_on() {
        let (mut stays, began) = (Encoder::new(640, 480).unwrap(), Instant::now());
        stays.encode(&busy(640, 480, 0), true, began).unwrap().expect("a picture");
        for round in 1..=60 {
            let mut goes = Encoder::new(640, 480).unwrap();
            goes.encode(&busy(640, 480, round), true, began).unwrap().expect("a picture");
            drop(goes);
        }
        stays.encode(&busy(640, 480, 99), true, began + STEP).unwrap().expect("a picture");
    }

    /// libwebrtc has an H.264 encoder and decoder inside, on some systems a copy of the same library.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn runs_beside_libwebrtc() {
        let factory = PeerConnectionFactory::default();
        let decoded = Arc::new(AtomicUsize::new(0));
        let count = decoded.clone();
        let sink = Arc::new(move |_, _: &crate::Frame| {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let (host, controller, _sharing) = loopback(&factory, sink, Duration::ZERO).await;
        let end = Instant::now() + Duration::from_secs(20);
        while decoded.load(Ordering::Relaxed) == 0 {
            assert!(Instant::now() < end, "libwebrtc decoded nothing");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let (mut encoder, mut pattern, mut decoder) = (pattern_encoder(), Pattern::new(), Decoder::new().unwrap());
        let before = decoded.load(Ordering::Relaxed);
        for _ in 0..60 {
            let began = Instant::now();
            let picture = pattern.next();
            let encoded = encoder.encode(&picture, false, began).unwrap().expect("a picture");
            assert_shows(&mut decoder, &encoded, &picture, Pattern::WIDTH, Pattern::HEIGHT);
            tokio::time::sleep(Duration::from_millis(33).saturating_sub(began.elapsed())).await;
        }
        let meanwhile = decoded.load(Ordering::Relaxed) - before;
        assert!(meanwhile >= 10, "libwebrtc decoded only {meanwhile} pictures meanwhile");

        let stats = controller.pc.get_stats().await.unwrap();
        let codecs: Vec<_> =
            stats.iter().filter_map(|s| if let RtcStats::Codec(c) = s { Some(c.codec.mime_type.to_lowercase()) } else { None }).collect();
        assert!(codecs.contains(&"video/h264".into()) && !codecs.contains(&"video/vp8".into()), "{codecs:?}");
        drop(host);
    }

    /// The page leaves the tunnel for the first picture that WebRTC shows, so that has to be the screen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_first_picture_by_webrtc_is_the_screen() {
        let first = Arc::new(Mutex::new(None));
        let keep = first.clone();
        let sink = Arc::new(move |_, frame: &crate::Frame| {
            keep.lock().unwrap().get_or_insert((frame.width, frame.height, frame.y.iter().copied().max()));
        });
        let (_host, _controller, _sharing) = loopback(&PeerConnectionFactory::default(), sink, Duration::from_millis(600)).await;
        let end = Instant::now() + Duration::from_secs(20);
        while first.lock().unwrap().is_none() {
            assert!(Instant::now() < end, "nothing was decoded");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let (width, height, brightest) = first.lock().unwrap().take().unwrap();
        // The encoder may begin with a smaller one. The black picture was 16:9, the drawn one is 16:10.
        assert_eq!(width * Pattern::HEIGHT as u32, height * Pattern::WIDTH as u32, "{width} x {height}");
        assert!(brightest > Some(100), "it is black: {brightest:?}");
    }
}
