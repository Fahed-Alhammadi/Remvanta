use std::sync::{atomic::Ordering, mpsc as events};

use remvanta_protocol::{
    self as protocol, DeviceKey, Grant, Role,
    tunnel::{TunnelBinding, TunnelCheck, TunnelKey},
    wire,
};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use super::*;
use crate::{
    capture::Pattern,
    testtunnel::{Line, Page, Server},
};

/// A tunnel to a test server, and what it told the session.
struct Bench {
    tunnel: Tunnel,
    told: events::Receiver<RtcEvent>,
    server: Server,
    /// The keys of both ends, until they are given.
    ours: Option<Keys>,
    theirs: Option<Keys>,
}

/// The keys both ends of one tunnel come to.
fn pair() -> (Keys, Keys) {
    let (page, host) = (Page::new(), DeviceKey::generate().unwrap());
    let grant = Grant {
        session_id: Uuid::from_u128(9),
        host_device_id: Uuid::from_u128(1),
        controller_device_id: page.device,
        capabilities: vec!["view".into()],
        policy_revision: 1,
        grant_expiry: crate::grant::now_unix() + 3600,
    };
    let own = TunnelKey::generate().unwrap();
    let nonce = [1; 32];
    let binding = TunnelBinding {
        role: Role::Offer,
        grant: &grant,
        signer_device_id: grant.host_device_id,
        peer_device_id: page.device,
        n: 1,
        signer_key: own.public_key(),
        peer_key: &[],
        signer_nonce: nonce,
        peer_nonce: page.nonce,
    };
    let binding =
        wire::Binding { v: 1, device_id: grant.host_device_id, nonce: protocol::encode(&nonce), signature: host.sign(&binding.message()) };
    let offer = wire::TunnelDescription { n: 1, key: protocol::encode(own.public_key()), binding };
    let (answer, theirs) = page.answer(&offer, &grant, &host.public_key(), 0);
    let check = TunnelCheck {
        grant: &grant,
        role: Role::Answer,
        own_device_id: grant.host_device_id,
        peer_device_id: page.device,
        peer_public_key: &page.key.public_key(),
        own_nonce: nonce,
        peer_nonce: page.nonce,
        now: crate::grant::now_unix(),
        last_n: 0,
    };
    (check.keys(&answer, own).unwrap(), theirs)
}

impl Bench {
    async fn new(refuse: Option<u16>) -> Bench {
        let server = Server::start(refuse).await;
        let (tell, told) = events::channel();
        let tell = std::sync::Mutex::new(tell);
        let emit: Emit = Arc::new(move |event, _room| drop(tell.lock().unwrap().send(event)));
        let tunnel = Tunnel::start(&server.address, "a-token", Uuid::from_u128(9), 1, emit);
        let (ours, theirs) = pair();
        Bench { tunnel, told, server, ours: Some(ours), theirs: Some(theirs) }
    }

    /// Both ends are there and have their keys.
    async fn joined() -> (Bench, Line) {
        let mut bench = Bench::new(None).await;
        let line = Line { end: bench.server.end().await, keys: bench.theirs.take().unwrap() };
        bench.tunnel.open(bench.ours.take().unwrap());
        (bench, line)
    }

    async fn hears(&self) -> RtcEvent {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(event) = self.told.try_recv() {
                return event;
            }
            assert!(Instant::now() < end, "nothing came");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn gone(&self) -> Gone {
        loop {
            if let RtcEvent::TunnelGone(gone) = self.hears().await {
                return gone;
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_goes_out_and_nothing_is_read_before_the_keys() {
    let mut bench = Bench::new(None).await;
    let mut line = Line { end: bench.server.end().await, keys: bench.theirs.take().unwrap() };
    assert_eq!(line.end.path, "/ws/v1/tunnel?session=00000000-0000-0000-0000-000000000009&n=1");
    assert_eq!((line.end.token.as_str(), line.end.protocol.as_str()), ("Bearer a-token", "remvanta.tunnel.v1"));
    assert!(bench.tunnel.send(CONTROL, b"first"));
    // The page's first word can be faster than its answer.
    line.control("early").await;
    assert!(line.end.quiet(Duration::from_millis(300)).await);
    assert!(bench.told.try_recv().is_err());
    bench.tunnel.open(bench.ours.take().unwrap());
    assert_eq!(line.next().await.unwrap(), (CONTROL, b"first".to_vec()));
    assert!(matches!(bench.hears().await, RtcEvent::Message(data) if data == b"early"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn long_messages_go_in_pieces_both_ways() {
    let (bench, mut line) = Bench::joined().await;
    let long: Vec<u8> = (0..100_000u32).map(|n| n as u8).collect();
    line.message(CLIPBOARD, &long).await;
    line.message(FILE_BYTES, &long[..32_776]).await;
    line.message(FILE_TEXT, b"").await;
    assert!(matches!(bench.hears().await, RtcEvent::Clipboard(data) if data == long));
    assert!(matches!(bench.hears().await, RtcEvent::Files(data, true) if data == long[..32_776]));
    assert!(matches!(bench.hears().await, RtcEvent::Files(data, false) if data.is_empty()));
    assert!(bench.tunnel.send(CLIPBOARD, &long));
    assert_eq!(line.hears(CLIPBOARD).await, long);
    let files = bench.tunnel.files_wire();
    assert!(files.send(&long[..32_776], true) && files.send(b"{}", false));
    assert_eq!(line.hears(FILE_BYTES).await, long[..32_776]);
    assert_eq!(line.hears(FILE_TEXT).await, b"{}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_no_honest_page_sends_ends_the_tunnel() {
    // A message without an end, a piece without a head, and one that is neither the last nor not.
    for bad in ["endless", "empty", "flag", "text", "replayed", "too long"] {
        let (bench, mut line) = Bench::joined().await;
        match bad {
            "endless" => {
                for _ in 0..7 {
                    // It may be gone before the last one.
                    let frame = line.keys.send.seal(CLIPBOARD, &[&[0u8][..], &[7; 32_767]].concat()).unwrap();
                    line.end.try_raw(Message::binary(frame)).await;
                }
            }
            "empty" => line.frame(FILE_TEXT, b"").await,
            "flag" => line.frame(FILE_TEXT, &[2, 1]).await,
            "text" => line.end.send_raw(Message::text("hello")).await,
            "replayed" => {
                let frame = line.keys.send.seal(CONTROL, b"once").unwrap();
                line.end.send_raw(Message::binary(frame.clone())).await;
                line.end.send_raw(Message::binary(frame)).await;
            }
            _ => line.end.send_raw(Message::binary(vec![1; 50_000])).await,
        }
        assert_eq!(bench.gone().await, Gone::Cut, "{bad}");
        assert!(!bench.tunnel.send(CONTROL, b"after"), "{bad}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_knows_no_tunnel_is_not_asked_again() {
    for (status, gone) in
        [(200, Gone::Never), (400, Gone::Never), (404, Gone::Never), (409, Gone::Never), (401, Gone::Cut), (502, Gone::Cut)]
    {
        assert_eq!(Bench::new(Some(status)).await.gone().await, gone, "{status}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_code_of_a_close_says_what_follows() {
    for (code, gone) in [(4001, Gone::Cut), (4002, Gone::Ended), (1008, Gone::Cut)] {
        // Also while the keys are still waited for.
        let mut bench = Bench::new(None).await;
        bench.server.end().await.close(code).await;
        assert_eq!(bench.gone().await, gone, "{code}");
        let (bench, line) = Bench::joined().await;
        line.end.close(code).await;
        assert_eq!(bench.gone().await, gone, "{code}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_tunnel_is_closed_at_once_and_sends_nothing_more() {
    let (bench, mut line) = Bench::joined().await;
    let wire = bench.tunnel.files_wire();
    drop(bench.tunnel);
    assert!(!wire.send(b"late", false));
    assert_eq!(wire.buffered(), 0);
    assert_eq!(line.next().await, None);
}

#[tokio::test]
async fn control_goes_first_and_files_last() {
    let queue = Queue::default();
    let long = vec![0; 40_000];
    assert!(queue.message(FILE_BYTES, &long) && queue.message(FILE_TEXT, b"f"));
    assert!(queue.picture(7, &Encoded { data: vec![9; 40_000], whole: true }));
    assert!(queue.message(CLIPBOARD, b"c") && queue.message(CONTROL, b"k"));
    let mut kinds = Vec::new();
    for _ in 0..13 {
        let (kind, content) = queue.next().await.unwrap();
        assert!(content.len() <= PIECE);
        if kind == PICTURE {
            assert_eq!(content[1..5], 7u32.to_be_bytes());
        }
        // The first byte says which piece is the last, and of a picture that it is whole.
        kinds.push((kind, if kind == CONTROL { 0 } else { content[0] }));
    }
    let piece = (FILE_BYTES, 0);
    let of_it = (PICTURE, 2);
    let before = [(CONTROL, 0), (CLIPBOARD, 1), of_it, of_it, of_it, of_it, (PICTURE, 3)];
    assert_eq!(kinds, [&before[..], &[piece, piece, piece, piece, (FILE_BYTES, 1), (FILE_TEXT, 1)]].concat());
}

#[tokio::test]
async fn sound_goes_after_control_and_is_never_sent_late() {
    let (queue, began) = (Queue::default(), Instant::now());
    let packet = |n: u8| vec![0, 0, 0, n, 1, 2, 3];
    // For a minute nothing is taken off: a line that stands still.
    for n in 0..3000u32 {
        queue.sound(packet(n as u8), began + n * Duration::from_millis(20));
        assert!(queue.waiting().bytes[rank(SOUND)] <= 11 * 7);
    }
    assert!(queue.message(CONTROL, b"k"), "that is no reason to end the tunnel");

    let (queue, now) = (Queue::default(), Instant::now());
    for (n, age) in [(1, 260), (2, 230), (3, 100), (4, 0)] {
        queue.sound(packet(n), now.checked_sub(Duration::from_millis(age)).unwrap());
    }
    assert!(queue.message(CLIPBOARD, b"c") && queue.message(CONTROL, b"k"));
    let mut came = Vec::new();
    for _ in 0..4 {
        came.push(queue.next().await.unwrap());
    }
    assert_eq!(came, [(CONTROL, b"k".to_vec()), (SOUND, packet(3)), (SOUND, packet(4)), (CLIPBOARD, b"\x01c".to_vec())]);
    assert_eq!(queue.waiting().bytes, [0; 5]);
    // It also becomes too old when none comes after it.
    queue.sound(packet(5), Instant::now());
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(queue.message(CLIPBOARD, b"c"));
    assert_eq!(queue.next().await.unwrap().0, CLIPBOARD);
}

#[tokio::test]
async fn a_picture_makes_room_for_the_sound_beside_it() {
    // Without its keys nothing else takes from the queue.
    let bench = Bench::new(None).await;
    let queue = &bench.tunnel.queue;
    let picture = Encoded { data: vec![9; 40_000], whole: true };
    let kinds = async |count: usize| {
        let (mut kinds, began) = (Vec::new(), Instant::now());
        for _ in 0..count {
            kinds.push(queue.next().await.unwrap().0);
        }
        (kinds, began.elapsed())
    };
    // One piece takes 65 ms at 1 Mbit/s. Without sound nothing waits for that.
    queue.flow(1_000.0, Instant::now());
    assert!(queue.picture(1, &picture));
    let (all, took) = kinds(5).await;
    assert!(all == [PICTURE; 5] && took < Duration::from_millis(50), "{all:?} in {took:?}");

    let sound = bench.tunnel.sound().unwrap();
    assert!(queue.picture(2, &picture) && queue.message(FILE_BYTES, b"f"));
    assert_eq!(kinds(1).await.0, [PICTURE]);
    queue.sound(vec![0, 0, 0, 1, 5], Instant::now());
    let (rest, took) = kinds(6).await;
    assert_eq!(rest, [SOUND, PICTURE, PICTURE, PICTURE, PICTURE, FILE_BYTES]);
    assert!((180..400).contains(&took.as_millis()), "the other four took {took:?}");

    // They go at once again when no sound goes this way any more.
    drop(sound);
    assert!(queue.picture(3, &picture));
    assert!(kinds(5).await.1 < Duration::from_millis(50));
}

#[test]
fn what_waits_has_an_end() {
    for (kind, size) in [(CONTROL, 1_000), (CLIPBOARD, 100_000), (FILE_BYTES, 32_776)] {
        let queue = Queue::default();
        let took = (0..100_000).take_while(|_| queue.message(kind, &vec![0; size])).count();
        assert!(took * size <= 5 << 20, "{kind} took {took}");
        assert!(!queue.message(CONTROL, b"x"), "a tunnel that is not read is over");
    }
}

fn drawn(pattern: &mut Pattern) -> VideoFrame<I420Buffer> {
    VideoFrame::new(VideoRotation::VideoRotation0, pattern.next())
}

/// Shows 30 pictures a second to the taker, until it is dropped.
struct Moving(Arc<std::sync::atomic::AtomicBool>);

impl Moving {
    fn start(taker: Box<dyn PictureSink>) -> Moving {
        let over = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = over.clone();
        std::thread::spawn(move || {
            let mut pattern = Pattern::new();
            while !stop.load(Ordering::Relaxed) {
                let picture = drawn(&mut pattern);
                let began = Instant::now();
                taker.picture(&picture);
                assert!(began.elapsed() < Duration::from_millis(500), "the capture was held up");
                std::thread::sleep(Duration::from_millis(33));
            }
        });
        Moving(over)
    }
}

impl Drop for Moving {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pictures_begin_whole_stop_and_begin_whole_again() {
    let (mut bench, mut line) = Bench::joined().await;
    let moving = Moving::start(bench.tunnel.pictures().unwrap());
    let mut last = 0;
    for turn in 0..20 {
        let (n, whole, data) = line.picture().await;
        assert_eq!((n, whole), (last + 1, turn == 0));
        assert_eq!(data[..4], [0, 0, 0, 1]);
        bench.tunnel.acked(n);
        last = n;
    }
    bench.tunnel.no_pictures();
    // One may be under way.
    let stopped = Instant::now();
    while let Ok((n, _, _)) = tokio::time::timeout(Duration::from_millis(500), line.picture()).await {
        assert!(stopped.elapsed() < Duration::from_secs(1), "it goes on");
        bench.tunnel.acked(n);
        last = n;
    }
    drop(moving);
    let _moving = Moving::start(bench.tunnel.pictures().unwrap());
    let (n, whole, _) = line.picture().await;
    assert_eq!((n, whole), (last + 1, true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_still_screen_costs_nothing_and_answers_a_key() {
    let (mut bench, mut line) = Bench::joined().await;
    let taker = bench.tunnel.pictures().unwrap();
    let still = drawn(&mut Pattern::new());
    taker.picture(&still);
    let (n, _, _) = line.picture().await;
    bench.tunnel.acked(n);
    // Some systems give a picture 30 times a second whether something changed or not.
    for _ in 0..15 {
        taker.picture(&still);
        tokio::time::sleep(Duration::from_millis(33)).await;
    }
    assert!(line.end.quiet(Duration::from_millis(100)).await);
    bench.tunnel.key(n);
    let (again, whole, _) = line.picture().await;
    assert_eq!((again, whole), (n + 1, true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_that_answers_nothing_gets_only_a_few_pictures() {
    let (mut bench, mut line) = Bench::joined().await;
    let _moving = Moving::start(bench.tunnel.pictures().unwrap());
    let (mut last, began) = (0, Instant::now());
    while began.elapsed() < Duration::from_secs(3) {
        if let Ok((n, _, _)) = tokio::time::timeout(Duration::from_millis(200), line.picture()).await {
            last = n;
        }
    }
    assert!((1..30).contains(&last), "{last} pictures of about 90");
}

#[test]
fn a_still_screen_goes_again_when_it_may_be_wider() {
    assert!(worth(true, false, 1280, 1280) && worth(false, true, 1280, 1920));
    assert!(worth(false, false, 1920, 1280), "it was blurred");
    assert!(!worth(false, false, 1920, 1920) && !worth(false, false, 1280, 1920));
}

#[tokio::test]
async fn files_wait_for_the_word_that_they_were_read_and_nothing_else_does() {
    let queue = Queue::default();
    // Two messages of a file: each four full pieces and a small one.
    for _ in 0..2 {
        assert!(queue.message(FILE_BYTES, &[0; 32_776]));
    }
    let next = async |count: usize| {
        let mut came = Vec::new();
        for _ in 0..count {
            let frame = tokio::time::timeout(Duration::from_millis(100), queue.next()).await;
            came.extend(frame.ok().flatten().map(|(kind, content)| (kind, content.len())));
        }
        came
    };
    let piece = (FILE_BYTES, PIECE);
    let small = (FILE_BYTES, 13);
    assert_eq!(next(9).await, [piece, piece, piece, piece, small, piece, piece, piece]);
    queue.message(CONTROL, b"k");
    queue.message(CLIPBOARD, b"c");
    assert_eq!(next(3).await, [(CONTROL, 1), (CLIPBOARD, 2)]);
    // As the session does it for the page's word.
    queue.waiting().window.read(8_192, 5, Instant::now());
    assert_eq!(next(3).await, [piece, small]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_page_is_told_how_much_of_its_files_was_read_and_when() {
    let (_bench, mut line) = Bench::joined().await;
    let told = |data: Vec<u8>| {
        let word: serde_json::Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(word["t"], "read");
        (word["bytes"].as_u64().unwrap(), word["at"].as_u64().unwrap())
    };
    line.frame(FILE_BYTES, &[&[0][..], &[1; 8_191]].concat()).await;
    let first = told(line.hears(CONTROL).await);
    assert_eq!(first.0, 8_192);
    tokio::time::sleep(Duration::from_millis(300)).await;
    line.frame(FILE_BYTES, &[1; 11]).await;
    let since = Instant::now();
    let last = told(line.hears(CONTROL).await);
    assert_eq!(last.0, 8_203);
    // The time is that of the reading, not that of the word, which waited for more.
    assert!(since.elapsed() >= Duration::from_millis(80));
    assert!((290..380).contains(&(last.1 - first.1)), "{first:?} {last:?}");
    line.message(CLIPBOARD, b"x").await;
    assert!(line.end.quiet(Duration::from_millis(300)).await, "nothing new to tell");
}

#[test]
fn a_picture_fits_the_width_and_the_encoder() {
    assert_eq!(fit((1920, 1080), 1920), Some((1920, 1080)));
    assert_eq!(fit((1920, 1080), 1280), Some((1280, 720)));
    assert_eq!(fit((1280, 800), 1920), Some((1280, 800)), "never larger");
    assert_eq!(fit((1366, 768), 1280), Some((1280, 718)));
    for screen in [(1920, 3413), (1920, 6000), (1081, 1921), (1920, 17), (1920, 500)] {
        for width in [1920, 1280] {
            let (w, h) = fit(screen, width).unwrap();
            assert!(w <= width && w % 2 == 0 && h % 2 == 0, "{screen:?} became {w} x {h}");
            assert!(Encoder::new(w, h).is_ok(), "{screen:?} became {w} x {h}");
        }
    }
    assert_eq!(fit((8, 8), 1920), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_session_did_not_hear_yet_has_an_end_whole_messages_and_all() {
    let mut server = Server::start(None).await;
    // A session loop that is busy with something else: it gives no room back.
    let unheard = Arc::new(Mutex::new((0, Vec::new())));
    let keeps = unheard.clone();
    let emit: Emit = Arc::new(move |event, room| {
        if let RtcEvent::Clipboard(data) = event {
            let mut unheard = keeps.lock().unwrap();
            unheard.0 += data.len();
            unheard.1.push(room);
        }
    });
    let mut tunnel = Tunnel::start(&server.address, "a-token", Uuid::from_u128(9), 1, emit);
    let (ours, theirs) = pair();
    let mut line = Line { end: server.end().await, keys: theirs };
    tunnel.open(ours);
    let send = async {
        for _ in 0..100 {
            line.message(CLIPBOARD, &vec![b'x'; 190_000]).await;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(3), send).await;
    let bytes = unheard.lock().unwrap().0;
    assert!((1 << 20..=UNHEARD).contains(&bytes), "{bytes} bytes wait");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_piece_with_nothing_in_it_that_is_not_the_last_ends_the_tunnel() {
    let (bench, mut line) = Bench::joined().await;
    line.frame(CLIPBOARD, &[0]).await;
    assert_eq!(bench.gone().await, Gone::Cut);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_in_tiny_pieces_ends_the_tunnel() {
    let (bench, mut line) = Bench::joined().await;
    let send = async {
        for _ in 0..20_000 {
            let frame = line.keys.send.seal(CLIPBOARD, &[0, 7]).unwrap();
            line.end.try_raw(Message::binary(frame)).await;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), send).await;
    assert_eq!(bench.gone().await, Gone::Cut);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_that_never_hears_does_not_keep_the_tunnel_open() {
    let mut server = Server::start(None).await;
    let (tell, gone) = events::channel();
    let kept = Mutex::new((tell, Vec::new()));
    let emit: Emit = Arc::new(move |event, room| {
        let mut kept = kept.lock().unwrap();
        kept.1.push(room);
        if let RtcEvent::TunnelGone(gone) = event {
            let _ = kept.0.send(gone);
        }
    });
    let mut tunnel = Tunnel::start(&server.address, "a-token", Uuid::from_u128(9), 1, emit);
    let (ours, theirs) = pair();
    let mut line = Line { end: server.end().await, keys: theirs };
    tunnel.open(ours);
    let send = async {
        for _ in 0..(5 << 20) / 32_768 {
            line.frame(CONTROL, &[b'x'; 32_768]).await;
        }
    };
    // Until nothing more is taken. A busy machine needs a while for that.
    let _ = tokio::time::timeout(Duration::from_secs(6), send).await;
    let gone = tokio::task::spawn_blocking(move || gone.recv_timeout(DEAF + Duration::from_secs(10))).await.unwrap();
    assert_eq!(gone, Ok(Gone::Cut));
}
