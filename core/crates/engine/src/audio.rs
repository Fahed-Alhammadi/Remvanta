//! The sound a host plays, sent to a controller that was allowed to hear it.
//!
//! The host records what its default output plays (not a microphone): a "monitor" of the
//! sound server on Linux, loopback recording on Windows and on macOS. There is one `Recording`
//! in a session that was granted `audio`, 48 kHz stereo, and it goes to the path that is used:
//! WebRTC's audio track, or packets for the tunnel (`sound_out.rs`).

use std::{
    any::Any,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, TryLockError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

pub const RATE: u32 = 48_000;
pub const CHANNELS: u32 = 2;
/// Samples in the 10 ms pieces a `SoundSink` gets: both channels together.
pub const PIECE: usize = (RATE / 100 * CHANNELS) as usize;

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
    /// A tone whose pitch says when it was made: 400 Hz and 100 more for each second of the clock,
    /// again and again after 20 seconds. For tests of how late the sound is.
    Clock,
}

/// The device to record from.
struct Monitor {
    host: cpal::Host,
    device: cpal::Device,
    /// The form its sound comes in.
    config: cpal::SupportedStreamConfig,
    /// The output whose sound it is: the default one.
    output: cpal::DeviceId,
}

/// Which output is the default one now.
fn output(host: &cpal::Host) -> Option<cpal::DeviceId> {
    host.default_output_device()?.id().ok()
}

fn monitor() -> Option<Monitor> {
    #[cfg(target_os = "linux")]
    {
        // The sound server gives every output a source named after it that carries what
        // the output plays.
        let host = cpal::host_from_id(cpal::HostId::PulseAudio).ok()?;
        let output = output(&host)?;
        let wanted = format!("{output}.monitor");
        let device = host.devices().ok()?.find(|d| d.id().is_ok_and(|id| id.to_string() == wanted))?;
        let config = device.default_input_config().ok()?;
        Some(Monitor { host, device, config, output })
    }
    #[cfg(not(target_os = "linux"))]
    {
        // Recording from an output device is loopback recording on Windows and macOS.
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let output = device.id().ok()?;
        let config = device.default_output_config().ok()?;
        Some(Monitor { host, device, config, output })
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

/// Where the sound goes, 10 ms at a time.
pub type SoundSink = Box<dyn FnMut(&[i16]) + Send>;

/// The recording of a session. Dropping it ends it: nothing more goes out from that moment.
pub struct Recording {
    sink: Arc<Mutex<Option<SoundSink>>>,
    stop: Arc<AtomicBool>,
}

impl Recording {
    /// Records the computer's sound (or makes the test tone) for `sink`. `on_start` hears once that
    /// recording began, and false when there is nothing to record: at the start, or later for good.
    /// A recording that was dropped says nothing more.
    pub fn start(mode: AudioMode, sink: SoundSink, on_start: impl Fn(bool) + Send + 'static) -> Recording {
        let recording = Recording { sink: Arc::new(Mutex::new(Some(sink))), stop: Arc::default() };
        recording.run(mode, on_start);
        recording
    }

    fn run(&self, mode: AudioMode, on_start: impl Fn(bool) + Send + 'static) {
        let (sink, stop) = (self.sink.clone(), self.stop.clone());
        let send = move |piece: &[i16]| {
            if let Some(sink) = sink.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
                sink(piece);
            }
        };
        let dropped = stop.clone();
        let on_start = move |works| {
            if works || !dropped.load(Ordering::Relaxed) {
                on_start(works);
            }
        };
        let work = move || match mode {
            AudioMode::Off => on_start(false),
            AudioMode::System => record(&stop, send, on_start),
            AudioMode::Tone => {
                on_start(true);
                tone(&stop, send, |_| 440.0);
            }
            AudioMode::Clock => {
                on_start(true);
                let began = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
                tone(&stop, send, |second| 400.0 + 100.0 * ((began + second) % 20.0));
            }
        };
        if let Err(error) = std::thread::Builder::new().name("remvanta-audio".into()).spawn(work) {
            log!("no sound, its thread did not start: {error}");
        }
    }

    /// From now on the sound goes here, and nowhere else.
    pub fn send_to(&self, sink: SoundSink) {
        self.set(Some(sink));
    }

    /// Tells whether anything of it still goes on, also once this is dropped.
    #[cfg(test)]
    pub fn watch(&self) -> impl Fn() -> bool + use<> {
        let (sink, stop) = (self.sink.clone(), self.stop.clone());
        move || sink.lock().unwrap().is_some() || !stop.load(Ordering::Relaxed)
    }

    fn set(&self, sink: Option<SoundSink>) {
        *self.sink.lock().unwrap_or_else(PoisonError::into_inner) = sink;
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.set(None);
    }
}

/// A tone, in step with the clock. `hertz` gives its pitch at each second since it began.
fn tone(stop: &AtomicBool, mut send: impl FnMut(&[i16]), hertz: impl Fn(f64) -> f64) {
    let (began, mut sent, mut phase, mut made) = (Instant::now(), 0u32, 0f64, 0f64);
    let mut piece = [0i16; PIECE];
    while !stop.load(Ordering::Relaxed) {
        for pair in piece.as_chunks_mut::<2>().0 {
            let value = (phase.sin() * 8000.0) as i16;
            (pair[0], pair[1]) = (value, value);
            phase = (phase + std::f64::consts::TAU * hertz(made / f64::from(RATE)) / f64::from(RATE)) % std::f64::consts::TAU;
            made += 1.0;
        }
        send(&piece);
        sent += 1;
        if let Some(rest) = (Duration::from_millis(10) * sent).checked_sub(began.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

/// An output that is being recorded. Dropping it ends that.
struct Source {
    rate: u32,
    incoming: mpsc::Receiver<Vec<i16>>,
    /// Whether it is of no use any more: it broke, or the computer plays on another output now.
    gone: Box<dyn FnMut() -> bool>,
    _stream: Box<dyn Any>,
}

/// How long there may be nothing to record before that is told: headphones that are plugged in or
/// a sound server that starts again take a moment.
const AWAY: Duration = Duration::from_secs(10);
/// The wait before the next try to open it.
const AGAIN: Duration = Duration::from_millis(500);
/// What worked for so long and is lost then was not lost all the time.
const LASTED: Duration = Duration::from_secs(1);
/// How often it is looked at which output is the default one. macOS and Linux do not tell.
const LOOK: Duration = Duration::from_secs(1);
/// How long a recording waits for the one before it to let go of the device.
const TURN: Duration = Duration::from_secs(5);

fn stopped(stop: &AtomicBool) -> bool {
    stop.load(Ordering::Relaxed)
}

/// Sleeps, but not on after `stop`.
fn rest(stop: &AtomicBool, time: Duration) {
    let began = Instant::now();
    while !stopped(stop) && began.elapsed() < time {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What the computer plays, until `stop` is set.
fn record(stop: &AtomicBool, send: impl FnMut(&[i16]), on_start: impl Fn(bool)) {
    /// One at a time: the one before may still be letting go of the device.
    static RECORDS: Mutex<()> = Mutex::new(());
    let Some(_records) = turn(&RECORDS, stop, TURN) else { return on_start(false) };
    follow(stop, send, on_start, open, AWAY);
}

/// Waits until no other recording runs, but not on after `stop` and not longer than `patience`: the
/// sound system can hang, and a thread that waits for it must not stay for ever.
fn turn<'a>(records: &'a Mutex<()>, stop: &AtomicBool, patience: Duration) -> Option<MutexGuard<'a, ()>> {
    let began = Instant::now();
    while !stopped(stop) && began.elapsed() < patience {
        match records.try_lock() {
            Ok(mine) => return Some(mine),
            Err(TryLockError::Poisoned(mine)) => return Some(mine.into_inner()),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    None
}

/// Records what `open` gives, and opens it again each time it is gone. Ends when there was nothing to
/// record for as long as `patience`.
fn follow(
    stop: &AtomicBool,
    mut send: impl FnMut(&[i16]),
    on_start: impl Fn(bool),
    mut open: impl FnMut() -> Option<Source>,
    patience: Duration,
) {
    let (mut told, mut away) = (false, Instant::now());
    while !stopped(stop) {
        let Some(mut source) = open() else {
            if away.elapsed() >= patience {
                log!("the sound of this computer cannot be recorded");
                return on_start(false);
            }
            rest(stop, AGAIN.min(patience));
            continue;
        };
        if !std::mem::replace(&mut told, true) {
            on_start(true);
        }
        let opened = Instant::now();
        let mut resampler = Resampler::new(source.rate);
        let mut waiting: Vec<i16> = Vec::with_capacity(PIECE * 8);
        while !stopped(stop) && !(source.gone)() {
            let piece = match source.incoming.recv_timeout(Duration::from_millis(100)) {
                Ok(piece) => piece,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            resampler.push(&piece, &mut waiting);
            let whole = waiting.len() / PIECE * PIECE;
            for ready in waiting[..whole].as_chunks::<PIECE>().0 {
                send(ready);
            }
            waiting.drain(..whole);
        }
        if stopped(stop) {
            return;
        }
        drop(source);
        if opened.elapsed() >= LASTED {
            log!("the sound output is gone or another one is used; the recording begins again");
            away = Instant::now();
        } else if away.elapsed() >= patience {
            // It opens each time and breaks at once.
            log!("the sound of this computer cannot be recorded");
            return on_start(false);
        } else {
            rest(stop, AGAIN.min(patience));
        }
    }
}

/// Begins to record what the computer plays.
fn open() -> Option<Source> {
    let Monitor { host, device, config, output: opened } = monitor()?;
    let (channels, rate) = (usize::from(config.channels()), config.sample_rate());
    let format = config.sample_format();
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut config = cpal::StreamConfig::from(config);
    // Left to itself the sound server hands over two seconds at once. With less than half a second it
    // throws sound away, because cpal lets it keep no more than that (tried with 20 ms to 2 s).
    #[cfg(target_os = "linux")]
    {
        config.buffer_size = cpal::BufferSize::Fixed(rate / 2);
    }
    // The system's own thread hands the sound over; this thread shapes and sends it.
    let (pieces, incoming) = mpsc::sync_channel::<Vec<i16>>(64);
    let lost = Arc::new(AtomicBool::new(false));
    let failed = {
        let lost = lost.clone();
        move |error: cpal::Error| {
            use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
            // After these it goes on by itself.
            if !matches!(error.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                lost.store(true, Ordering::Relaxed);
            }
        }
    };
    let stream = match format {
        cpal::SampleFormat::F32 => {
            let pieces = pieces.clone();
            device.build_input_stream(
                config,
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
                config,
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
                config,
                move |data: &[i32], _: &cpal::InputCallbackInfo| {
                    let _ = pieces.try_send(stereo(data, channels, |v| (v >> 16) as i16));
                },
                failed,
                None,
            )
        }
        _ => return None,
    };
    let stream = stream.ok()?;
    stream.play().ok()?;
    let mut looked = Instant::now();
    let gone = Box::new(move || {
        if looked.elapsed() >= LOOK {
            looked = Instant::now();
            if output(&host).as_ref() != Some(&opened) {
                return true;
            }
        }
        lost.load(Ordering::Relaxed)
    });
    Some(Source { rate, incoming, gone, _stream: Box::new(stream) })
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

    /// An output of the test: what it plays comes from the sender, and the flag says that it is gone.
    fn output_of_the_test(rate: u32) -> (mpsc::Sender<Vec<i16>>, Arc<AtomicBool>, Source) {
        let (play, incoming) = mpsc::channel();
        let gone = Arc::new(AtomicBool::new(false));
        let flag = gone.clone();
        (play, gone, Source { rate, incoming, gone: Box::new(move || flag.load(Ordering::Relaxed)), _stream: Box::new(()) })
    }

    struct StopAtEnd<'a>(&'a AtomicBool);

    impl Drop for StopAtEnd<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    /// Waits for what another thread does.
    fn until(what: &str, done: impl Fn() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_sound_goes_on_when_the_output_is_lost_and_another_one_comes() {
        let (first, first_gone, one) = output_of_the_test(RATE);
        let (second, _, two) = output_of_the_test(24_000);
        // Between the two there is none for a moment.
        let mut outputs = vec![Some(one), None, None, Some(two)].into_iter();
        let (stop, heard, told) = (AtomicBool::new(false), Mutex::new(Vec::new()), Mutex::new(Vec::new()));
        std::thread::scope(|threads| {
            threads.spawn(|| {
                // Also when this fails: the recording below must end.
                let _stop = StopAtEnd(&stop);
                // A piece and a half: the half is not mixed with what the next output plays.
                first.send(vec![1; PIECE * 3 / 2]).unwrap();
                until("the first output", || *heard.lock().unwrap() == [1]);
                first_gone.store(true, Ordering::Relaxed);
                second.send(vec![2; PIECE]).unwrap();
                until("the second output", || heard.lock().unwrap().len() == 3);
            });
            let keep = |piece: &[i16]| heard.lock().unwrap().push(piece[0]);
            let on_start = |works| told.lock().unwrap().push(works);
            follow(&stop, keep, on_start, || outputs.next().flatten(), Duration::from_secs(30));
        });
        // The new output has another rate, and comes from silence.
        assert_eq!(*heard.lock().unwrap(), [1, 0, 2]);
        assert_eq!(*told.lock().unwrap(), [true]);
    }

    #[test]
    fn it_is_told_when_there_is_no_output_for_long_or_each_one_breaks_at_once() {
        let patience = Duration::from_millis(200);
        let ends = |open: &mut dyn FnMut() -> Option<Source>| {
            let (began, told) = (Instant::now(), Mutex::new(Vec::new()));
            follow(&AtomicBool::new(false), |_| {}, |works| told.lock().unwrap().push(works), open, patience);
            assert!(began.elapsed() >= patience, "a short absence is not told");
            assert!(began.elapsed() < Duration::from_secs(5), "it is told in time");
            told.into_inner().unwrap()
        };
        assert_eq!(ends(&mut || None), [false]);
        // Its sender is dropped: nothing will ever come.
        assert_eq!(ends(&mut || Some(output_of_the_test(RATE).2)), [true, false]);
    }

    #[test]
    fn who_waits_for_a_recording_that_hangs_gives_up_or_leaves_at_once() {
        let records = Mutex::new(());
        let hangs = records.lock().unwrap();
        let began = Instant::now();
        let stops: Vec<_> = (0..5).map(|_| AtomicBool::new(false)).collect();
        std::thread::scope(|threads| {
            let waiting: Vec<_> =
                stops.iter().map(|stop| threads.spawn(|| turn(&records, stop, Duration::from_secs(60)).is_none())).collect();
            for stop in &stops {
                stop.store(true, Ordering::Relaxed);
            }
            for thread in waiting {
                assert!(thread.join().unwrap());
            }
        });
        assert!(began.elapsed() < Duration::from_secs(30), "no thread stays");
        assert!(turn(&records, &AtomicBool::new(false), Duration::from_millis(100)).is_none());
        drop(hangs);
        assert!(turn(&records, &AtomicBool::new(false), Duration::from_millis(100)).is_some());
    }

    #[test]
    fn a_recording_that_was_dropped_does_not_say_that_it_failed() {
        let (tell, told) = mpsc::channel();
        let says = tell.clone();
        // Off fails at once. The first one is dropped before, the second one is not.
        let on_start = move |works| says.send(works).unwrap();
        let recording = Recording { sink: Arc::default(), stop: Arc::new(AtomicBool::new(true)) };
        recording.run(AudioMode::Off, on_start);
        assert!(told.recv_timeout(Duration::from_millis(200)).is_err());
        let _recording = Recording::start(AudioMode::Off, Box::new(|_| {}), move |works| tell.send(works).unwrap());
        assert!(!told.recv_timeout(Duration::from_secs(5)).unwrap());
    }

    #[test]
    fn silence_is_not_sound_and_one_channel_becomes_two() {
        assert!(!measure(&[0; 9600]).playing);
        assert_eq!(stereo(&[1i16, 2, 3], 1, |v| v), [1, 1, 2, 2, 3, 3]);
        assert_eq!(stereo(&[1i16, 2, 3, 4, 5, 6], 3, |v| v), [1, 2, 4, 5]);
    }
}
