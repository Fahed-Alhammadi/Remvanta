//! The sound a host plays, sent to a controller that was allowed to hear it.
//!
//! The host records what its default output plays (not a microphone): a "monitor" of the
//! sound server on Linux, loopback recording on Windows and on macOS. It is sent as one
//! audio track, 48 kHz stereo, only in a session that was granted `audio`.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use libwebrtc::{audio_frame::AudioFrame, audio_source::native::NativeAudioSource};

pub const RATE: u32 = 48_000;
pub const CHANNELS: u32 = 2;
/// Samples in the 10 ms pieces libwebrtc takes: both channels together.
const PIECE: usize = (RATE / 100 * CHANNELS) as usize;

/// What a host does when a session may hear it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AudioMode {
    /// This device does not offer its sound.
    #[default]
    Off,
    /// What the computer plays.
    System,
    /// A steady 440 Hz tone instead of the computer's sound: for tests, so that nothing a
    /// person listens to is ever recorded by one.
    Tone,
}

/// The device to record from and the form its sound comes in.
fn monitor() -> Option<(cpal::Device, cpal::SupportedStreamConfig)> {
    #[cfg(target_os = "linux")]
    {
        // The sound server gives every output a source named after it that carries what
        // the output plays.
        let host = cpal::host_from_id(cpal::HostId::PulseAudio).ok()?;
        let wanted = format!("{}.monitor", host.default_output_device()?.id().ok()?);
        let device = host.devices().ok()?.find(|d| d.id().is_ok_and(|id| id.to_string() == wanted))?;
        let config = device.default_input_config().ok()?;
        Some((device, config))
    }
    #[cfg(not(target_os = "linux"))]
    {
        // Recording from an output device is loopback recording on Windows and macOS.
        let device = cpal::default_host().default_output_device()?;
        let config = device.default_output_config().ok()?;
        Some((device, config))
    }
}

/// True when this computer can record what it plays. Asks for no permission.
pub fn available() -> bool {
    monitor().is_some()
}

/// Changes the rate of stereo sound by drawing straight lines between samples. Good enough
/// for the rates sound cards use, which are close to each other.
pub struct Resampler {
    from: u32,
    /// Where the next output sample lies in the input, counted from the last sample of
    /// the piece before.
    position: f64,
    last: [i16; 2],
}

impl Resampler {
    pub fn new(from: u32) -> Self {
        Resampler { from, position: 0.0, last: [0, 0] }
    }

    /// Takes interleaved stereo at the device's rate and adds the same sound at 48 kHz to `out`.
    pub fn push(&mut self, input: &[i16], out: &mut Vec<i16>) {
        if self.from == RATE {
            out.extend_from_slice(input);
            return;
        }
        let frames = input.len() / 2;
        let step = f64::from(self.from) / f64::from(RATE);
        // Sample 0 here is the last one of the piece before; sample n is input frame n - 1.
        let at = |n: usize, last: [i16; 2]| if n == 0 { last } else { [input[(n - 1) * 2], input[(n - 1) * 2 + 1]] };
        while self.position < frames as f64 {
            let whole = self.position.floor() as usize;
            let part = self.position - whole as f64;
            let (a, b) = (at(whole, self.last), at(whole + 1, self.last));
            for channel in 0..2 {
                out.push((f64::from(a[channel]) + (f64::from(b[channel]) - f64::from(a[channel])) * part).round() as i16);
            }
            self.position += step;
        }
        self.position -= frames as f64;
        if frames > 0 {
            self.last = [input[(frames - 1) * 2], input[(frames - 1) * 2 + 1]];
        }
    }
}

/// Makes interleaved stereo from sound with any number of channels.
fn stereo<T: Copy>(data: &[T], channels: usize, convert: impl Fn(T) -> i16) -> Vec<i16> {
    let mut out = Vec::with_capacity(data.len() / channels.max(1) * 2);
    for frame in data.chunks_exact(channels.max(1)) {
        let left = convert(frame[0]);
        out.push(left);
        out.push(if channels > 1 { convert(frame[1]) } else { left });
    }
    out
}

/// Sends the computer's sound (or the test tone) into `source` until `stop` is set.
/// `on_start` hears once whether recording could begin.
pub fn start(
    source: NativeAudioSource,
    stop: Arc<AtomicBool>,
    mode: AudioMode,
    runtime: tokio::runtime::Handle,
    on_start: impl Fn(bool) + Send + 'static,
) {
    let spawned = std::thread::Builder::new().name("remvanta-audio".into()).spawn(move || {
        let send = |samples: &[i16]| {
            let frame = AudioFrame { data: samples.into(), sample_rate: RATE, num_channels: CHANNELS, samples_per_channel: RATE / 100 };
            let _ = runtime.block_on(source.capture_frame(&frame));
        };
        if mode == AudioMode::Tone {
            on_start(true);
            let (began, mut sent, mut phase) = (Instant::now(), 0u32, 0f64);
            let mut piece = [0i16; PIECE];
            while !stop.load(Ordering::Relaxed) {
                for pair in piece.as_chunks_mut::<2>().0 {
                    let value = (phase.sin() * 8000.0) as i16;
                    (pair[0], pair[1]) = (value, value);
                    phase = (phase + std::f64::consts::TAU * 440.0 / f64::from(RATE)) % std::f64::consts::TAU;
                }
                send(&piece);
                sent += 1;
                // In step with the clock, 10 ms a piece.
                if let Some(rest) = (Duration::from_millis(10) * sent).checked_sub(began.elapsed()) {
                    std::thread::sleep(rest);
                }
            }
            return;
        }
        let Some((device, config)) = monitor() else { return on_start(false) };
        let (channels, rate) = (usize::from(config.channels()), config.sample_rate());
        // The system's own thread hands the sound over; this thread shapes and sends it.
        let (pieces, incoming) = mpsc::sync_channel::<Vec<i16>>(64);
        let failed = |_: cpal::Error| {};
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => {
                let pieces = pieces.clone();
                device.build_input_stream(
                    config.into(),
                    move |data: &[f32], _: &cpal::InputCallbackInfo| {
                        let _ = pieces.try_send(stereo(data, channels, |v| (v.clamp(-1.0, 1.0) * 32767.0) as i16));
                    },
                    failed,
                    None,
                )
            }
            cpal::SampleFormat::I16 => {
                let pieces = pieces.clone();
                device.build_input_stream(
                    config.into(),
                    move |data: &[i16], _: &cpal::InputCallbackInfo| {
                        let _ = pieces.try_send(stereo(data, channels, |v| v));
                    },
                    failed,
                    None,
                )
            }
            cpal::SampleFormat::I32 => {
                let pieces = pieces.clone();
                device.build_input_stream(
                    config.into(),
                    move |data: &[i32], _: &cpal::InputCallbackInfo| {
                        let _ = pieces.try_send(stereo(data, channels, |v| (v >> 16) as i16));
                    },
                    failed,
                    None,
                )
            }
            _ => return on_start(false),
        };
        let Ok(stream) = stream else { return on_start(false) };
        if stream.play().is_err() {
            return on_start(false);
        }
        on_start(true);
        let mut resampler = Resampler::new(rate);
        let mut waiting: Vec<i16> = Vec::with_capacity(PIECE * 8);
        while !stop.load(Ordering::Relaxed) {
            let Ok(piece) = incoming.recv_timeout(Duration::from_millis(100)) else { continue };
            resampler.push(&piece, &mut waiting);
            let whole = waiting.len() / PIECE * PIECE;
            for ready in waiting[..whole].as_chunks::<PIECE>().0 {
                send(ready);
            }
            waiting.drain(..whole);
        }
        drop(stream);
    });
    let _ = spawned;
}

/// What a controller hears, measured over a short while: for the speaker sign in an app
/// and for tests. Never the sound itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heard {
    /// False for silence.
    pub playing: bool,
    /// The pitch of a steady tone, from how often the sound crosses zero. Meaningless for
    /// anything else.
    pub hertz: u32,
}

/// Measures interleaved stereo at 48 kHz.
pub fn measure(samples: &[i16]) -> Heard {
    let left: Vec<i16> = samples.as_chunks::<2>().0.iter().map(|pair| pair[0]).collect();
    let peak = left.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
    let seconds = left.len() as f64 / f64::from(RATE);
    let hertz = if seconds > 0.0 { (crossings as f64 / 2.0 / seconds).round() as u32 } else { 0 };
    Heard { playing: peak > 200, hertz }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hertz: f64, frames: usize) -> Vec<i16> {
        (0..frames)
            .flat_map(|n| {
                let value = ((n as f64 * std::f64::consts::TAU * hertz / f64::from(rate)).sin() * 8000.0) as i16;
                [value, value]
            })
            .collect()
    }

    #[test]
    fn a_tone_keeps_its_pitch_through_the_resampler() {
        for rate in [44_100, 48_000, 96_000, 32_000] {
            let input = tone(rate, 440.0, rate as usize);
            let mut resampler = Resampler::new(rate);
            let mut out = Vec::new();
            // In uneven pieces, as a sound card hands them over.
            for piece in input.chunks(2 * 441) {
                resampler.push(piece, &mut out);
            }
            let frames = out.len() / 2;
            assert!((frames as i64 - 48_000).abs() <= 2, "{rate} Hz gave {frames} frames");
            let heard = measure(&out);
            assert!(heard.playing && (438..=442).contains(&heard.hertz), "{rate} Hz was heard as {heard:?}");
        }
    }

    #[test]
    fn silence_is_not_sound_and_one_channel_becomes_two() {
        assert!(!measure(&[0; 9600]).playing);
        assert_eq!(stereo(&[1i16, 2, 3], 1, |v| v), [1, 1, 2, 2, 3, 3]);
        assert_eq!(stereo(&[1i16, 2, 3, 4, 5, 6], 3, |v| v), [1, 2, 4, 5]);
    }
}
