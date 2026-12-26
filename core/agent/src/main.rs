//! remvanta-agent: the engine with a command line instead of windows. A development and
//! test tool. It is how the engine is tested end to end before, and without, an app.
//!
//!   remvanta-agent --state DIR server URL
//!   remvanta-agent --state DIR enroll CODE [NAME]
//!   remvanta-agent --state DIR ask URL [NAME] [--ask]     asks that server to add this computer; prints the code
//!                                                       and waits until it is accepted on the web page
//!   remvanta-agent --state DIR join LINE [NAME] [--ask]   the one line from the console: sets the server,
//!                                               enrolls, and turns the unattended switch on (not with --ask)
//!   remvanta-agent --state DIR sign-in            prints "OPEN <url>" and waits
//!   remvanta-agent --state DIR devices
//!   remvanta-agent --state DIR host [--approve] [--unattended] [--input-log FILE] [--test-pattern] [--fail-capture]
//!   remvanta-agent --state DIR capture-check [N]  what screen capture gives here, in 8 seconds
//!                                               (with N: 3 seconds of screen N of the list, from 0)
//!   remvanta-agent --state DIR connect DEVICE_ID [--control] [--unattended] [--frames N] [--snapshot FILE.png]
//!                                               [--display N]   (screen N of the host's list, from 0)
//!                                               [--hear]        (ask for the sound too, wait for it)
//!
//!   remvanta-agent --state DIR update --update-feed URL [--update-key BASE64] [--update-file PATH]
//!                              [--update-version X.Y.Z]
//!     looks for an update the way an app does, downloads it, checks it and puts it in the
//!     place of PATH. For tests: the real apps get the feed and the key from the core.
//!
//! `host --audio` offers the sound this computer plays. `host --audio-tone` offers a steady
//! 440 Hz tone instead, so that a test never records what a person listens to. The agent
//! never plays sound: `connect --hear` prints the pitch of what arrives.
//!                                               [--clipboard-send | --clipboard-fetch]
//!                                               [--send-file FILE | --receive-file]
//!
//! `--system-input` applies accepted input to this computer for real (its mouse and keyboard
//! move). Use it only on a test machine.
//!
//! `--unattended` on `host` turns this computer's unattended switch on (without it, the
//! switch is turned off); on `connect` it asks for a session nobody answers.
//!
//! `--clipboard-file FILE` makes FILE stand in for this device's clipboard (the real one is
//! never touched by the agent). A host with it offers the clipboard; `connect` with it asks
//! for the clipboard too, and `--clipboard-send` or `--clipboard-fetch` then passes text.
//!
//! `--files-dir DIR` is where received files go. A host with it offers file transfer and
//! takes what a controller sends; `connect` with it asks for files too. `--send-file FILE`
//! sends one and waits until the host saved it. `--receive-file` waits for a file the host
//! offers and accepts it. `host --offer-file FILE` offers FILE to each controller once it
//! is connected.
//!
//! `--test-pattern` sends a drawn picture instead of the real screen, so no permission is
//! needed and nothing private is shown.
//!
//! Without a server: `host --direct [--direct-password-file FILE] [--direct-port N]` lets
//! others in by its address, `connect --direct ADDRESS --direct-password-file FILE` uses it the
//! first time and `connect --direct ADDRESS` after that. `host --commands FILE` carries out
//! the commands it finds in FILE while it runs, and `tell JSON` gives one command. `find [NAME]`
//! waits until a computer (or that one) is found on the network, and `connect --direct --look` looks
//! around first, for a saved computer that has a new address.
//!
//! Every event is printed as one line of JSON. `host` runs until it is stopped. `connect`
//! ends the session after N frames and exits 0, or exits 1 if the session fails.

use std::{
    io::Write,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use libwebrtc::native::yuv_helper;
use remvanta_engine::{Command, Config, Engine, Event, FrameSink, InputEvent, InputMode};
use uuid::Uuid;

type Picture = Arc<Mutex<Option<(u32, u32, Vec<u8>)>>>;
type Pick = Box<dyn FnMut(&Event) -> Option<Result<()>>>;

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| -> Option<String> {
        let at = args.iter().position(|a| a == flag)?;
        args.remove(at);
        (at < args.len()).then(|| args.remove(at))
    };
    let state = PathBuf::from(take("--state").context("--state DIR is required")?);
    let input_log = take("--input-log");
    let frames_wanted: u64 = take("--frames").map(|v| v.parse()).transpose()?.unwrap_or(30);
    let stay: u64 = take("--stay").map(|v| v.parse()).transpose()?.unwrap_or(0);
    let snapshot = take("--snapshot");
    let keys = take("--keys");
    let display: Option<usize> = take("--display").map(|v| v.parse()).transpose()?;
    let (update_feed, update_key, update_file, update_version) =
        (take("--update-feed"), take("--update-key"), take("--update-file"), take("--update-version"));
    let clipboard_file = take("--clipboard-file");
    let (files_dir, send_file, offer_file) = (take("--files-dir"), take("--send-file"), take("--offer-file"));
    let platform = take("--platform");
    // Direct connections: the password comes from a file, never from the command line.
    let direct_password = take("--direct-password-file")
        .map(std::fs::read_to_string)
        .transpose()?
        .map(|text| remvanta_engine::Secret(text.trim_end_matches(['\r', '\n']).to_owned()));
    let direct_port: Option<u16> = take("--direct-port").map(|v| v.parse()).transpose()?;
    // A host does the commands (docs/core-interface.md, one JSON a line) it finds in this file.
    let commands = take("--commands").map(PathBuf::from);
    let mut flag = |name: &str| args.iter().position(|a| a == name).map(|at| args.remove(at)).is_some();
    let (approve, control, test_pattern, system_input, unattended) =
        (flag("--approve"), flag("--control"), flag("--test-pattern"), flag("--system-input"), flag("--unattended"));
    let (clipboard_send, clipboard_fetch, receive_file) = (flag("--clipboard-send"), flag("--clipboard-fetch"), flag("--receive-file"));
    let (audio, audio_tone, hear) = (flag("--audio"), flag("--audio-tone"), flag("--hear"));
    let (fail_capture, ask, direct, look) = (flag("--fail-capture"), flag("--ask"), flag("--direct"), flag("--look"));
    let action = args
        .first()
        .cloned()
        .context("an action is required: server, enroll, join, sign-in, devices, find, host, connect or capture-check")?;
    if action == "capture-check" {
        // Says what screen capture gives on this computer, without any server.
        let pick = args.get(1).and_then(|n| n.parse::<usize>().ok());
        let seen =
            remvanta_engine::capture::check(if pick.is_some() { 3 } else { 8 }, pick).context("screen capture is not available here")?;
        let permissions = remvanta_engine::permissions::current();
        println!(
            "{}",
            serde_json::json!({"sources": seen.displays.len(), "displays": seen.displays,
                "first_frame_ms": seen.first_frame_after.map(|d| d.as_millis() as u64), "frames": seen.frames,
                "temporary_errors": seen.temporary_errors, "permanent_errors": seen.permanent_errors,
                "left": seen.left, "top": seen.top, "width": seen.width, "height": seen.height,
                "system_says_screen": permissions.screen, "system_says_control": permissions.control})
        );
        return Ok(());
    }

    let config = Config {
        state_dir: state,
        // --platform: a test says it is another kind of computer than the one it runs on.
        platform: platform.unwrap_or_else(|| std::env::consts::OS.to_owned()),
        os_version: String::new(),
        app_version: update_version.clone().unwrap_or_else(|| concat!(env!("CARGO_PKG_VERSION"), "-agent").to_owned()),
        computer_name: std::env::var("REMVANTA_AGENT_NAME").unwrap_or_else(|_| "Remvanta agent".into()),
        // A computer that is added with the console's line is one to connect to.
        can_host: matches!(action.as_str(), "host" | "join" | "ask"),
        input: if system_input { InputMode::System } else { input_log.map(|p| InputMode::Log(p.into())).unwrap_or_default() },
        clipboard: clipboard_file.as_ref().map(|p| remvanta_engine::ClipboardMode::File(p.into())).unwrap_or_default(),
        files_dir: files_dir.as_ref().map(Into::into),
        files_worker: Some(remvanta_engine::Worker(std::sync::Arc::new(remvanta_engine::Inside))),
        test_pattern,
        audio: if audio_tone {
            remvanta_engine::AudioMode::Tone
        } else if audio {
            remvanta_engine::AudioMode::System
        } else {
            remvanta_engine::AudioMode::Off
        },
        // The agent never opens the speakers: it measures what arrives instead.
        audio_playout: false,
        audio_stats: true,
        fail_capture,
        hardware: None,
        trial: false,
        update: update_feed.clone().map(|feed| remvanta_engine::UpdateConfig {
            feed,
            public_key: update_key.clone().unwrap_or_else(|| remvanta_engine::update::PUBLIC_KEY.into()),
            executable: update_file.clone().map(PathBuf::from),
        }),
    };

    let (events_tx, events) = mpsc::channel::<Event>();
    let frame_count = Arc::new(AtomicU64::new(0));
    let last_frame: Picture = Arc::default();
    let sink: Option<FrameSink> = (action == "connect").then(|| {
        let (count, last, keep) = (frame_count.clone(), last_frame.clone(), snapshot.is_some());
        Arc::new(move |_session: Uuid, frame: &remvanta_engine::Frame| {
            let n = count.fetch_add(1, Ordering::Relaxed) + 1;
            // Keep a picture now and then, so the snapshot is of a late frame.
            if keep && n % 10 == 0 {
                let mut rgba = vec![0u8; (frame.width * frame.height * 4) as usize];
                yuv_helper::i420_to_abgr(
                    frame.y,
                    frame.stride_y,
                    frame.u,
                    frame.stride_u,
                    frame.v,
                    frame.stride_v,
                    &mut rgba,
                    frame.width * 4,
                    frame.width as i32,
                    frame.height as i32,
                );
                *last.lock().expect("frame") = Some((frame.width, frame.height, rgba));
            }
        }) as FrameSink
    });
    let engine = Engine::start(
        config,
        move |event| {
            println!("{}", serde_json::to_string(&event).unwrap_or_default());
            let _ = std::io::stdout().flush();
            let _ = events_tx.send(event);
        },
        sink,
    )?;

    // The first event is always the state as it was found.
    let wait = |what: &str, seconds: u64, mut pick: Pick| -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            let left = deadline.checked_duration_since(Instant::now()).ok_or_else(|| anyhow!("timed out waiting for {what}"))?;
            let event = events.recv_timeout(left).map_err(|_| anyhow!("timed out waiting for {what}"))?;
            if let Event::Error { code, message, .. } = &event {
                bail!("{code}: {message}");
            }
            if let Event::DirectFailed { code, .. } = &event {
                bail!("DIRECT_{}", code.to_uppercase());
            }
            if let Some(result) = pick(&event) {
                return result;
            }
        }
    };
    let online = |e: &Event| matches!(e, Event::State { online: true, .. }).then_some(Ok(()));

    let result = match action.as_str() {
        "update" => {
            engine.send(Command::UpdateCheck);
            let outcome = wait(
                "the look for an update",
                120,
                Box::new(|e| match e {
                    Event::Update { state, error, .. } => match state.as_str() {
                        "ready" | "current" | "manual" => Some(Ok(())),
                        "failed" => Some(Err(anyhow!("UPDATE_FAILED: {error}"))),
                        "unsupported" => Some(Err(anyhow!("this run has no update feed: give --update-feed"))),
                        _ => None,
                    },
                    _ => None,
                }),
            );
            // Only a version that was downloaded and checked can be put in place.
            engine.send(Command::UpdateInstall);
            let installed = wait(
                "the update to be put in place",
                3,
                Box::new(|e| match e {
                    Event::Update { state, error, .. } if state == "installed" || state == "failed" => {
                        Some(if state == "installed" { Ok(()) } else { Err(anyhow!("UPDATE_FAILED: {error}")) })
                    }
                    _ => None,
                }),
            );
            match (outcome, installed) {
                (Err(error), _) => Err(error),
                (Ok(()), result) => {
                    println!("{}", serde_json::json!({"result": "update", "installed": result.is_ok()}));
                    Ok(())
                }
            }
        }
        "tell" => {
            // Gives the core one command and shows what it says for a second.
            engine.send_json(args.get(1).context("tell JSON")?)?;
            std::thread::sleep(Duration::from_secs(1));
            Ok(())
        }
        "handover" => {
            // Prints the line with which another program takes this computer's place.
            wait("the server", 30, Box::new(online))?;
            engine.send(Command::Handover);
            wait(
                "the line",
                30,
                Box::new(|e| match e {
                    Event::Handover { join_line, .. } => {
                        println!("{join_line}");
                        Some(Ok(()))
                    }
                    _ => None,
                }),
            )
        }
        "server" => {
            let url = args.get(1).context("server URL")?.clone();
            let _ = events.recv_timeout(Duration::from_secs(5));
            engine.send(Command::SetServer { url: url.clone() });
            wait(
                "the server",
                30,
                Box::new(move |e| matches!(e, Event::State { server, .. } if *server == url.trim_end_matches('/')).then_some(Ok(()))),
            )
        }
        "enroll" => {
            engine.send(Command::Enroll {
                code: args.get(1).context("enroll CODE")?.clone(),
                name: args.get(2).cloned().unwrap_or_default(),
            });
            wait("enrollment", 30, Box::new(|e| matches!(e, Event::State { enrolled: true, .. }).then_some(Ok(()))))
        }
        "ask" => {
            // Only the server's address. Prints the code and waits until someone accepts it on the web page.
            // A computer that is added already may ask only when its server refuses it, which takes a moment to know.
            wait(
                "the server to refuse this computer",
                90,
                Box::new(|e| match e {
                    Event::State { enrolled, online, refused, .. } => (!enrolled || *online || !refused.is_empty()).then_some(Ok(())),
                    _ => None,
                }),
            )?;
            engine.send(Command::AskToJoin {
                server: args.get(1).context("ask URL")?.clone(),
                name: args.get(2).cloned().unwrap_or_default(),
                unattended: !ask,
                request: String::new(),
            });
            let shown = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            let seen = shown.clone();
            wait(
                "someone to accept this computer",
                16 * 60,
                Box::new(move |e| match e {
                    Event::State { asking: Some(asking), .. } if !asking.code.is_empty() && seen.lock().expect("code").is_empty() => {
                        *seen.lock().expect("code") = asking.code.clone();
                        println!("code {}", asking.code);
                        None
                    }
                    Event::State { asking: Some(asking), .. } if asking.confirm => Some(Ok(())),
                    Event::State { enrolled: true, asking: None, .. } if !seen.lock().expect("code").is_empty() => Some(Ok(())),
                    _ => None,
                }),
            )?;
            // Over plain http the core wants to hear that the codes are the same. Whoever runs this compares them.
            engine.send(Command::ConfirmAsking { code: shown.lock().expect("code").clone() });
            engine.send(Command::State);
            wait(
                "this computer to be added",
                30,
                Box::new(move |e| {
                    matches!(e, Event::State { enrolled: true, asking: None, unattended, .. } if *unattended != ask).then_some(Ok(()))
                }),
            )
        }
        "join" => {
            // The one line from the console. --ask leaves the unattended switch off.
            engine.send(Command::Join {
                line: args.get(1).context("join LINE")?.clone(),
                name: args.get(2).cloned().unwrap_or_default(),
                unattended: !ask,
                server_key: String::new(),
            });
            // Enrolled, and the switch is as it was asked for: the core saves it right after enrolling.
            wait(
                "enrollment",
                30,
                Box::new(move |e| matches!(e, Event::State { enrolled: true, unattended, .. } if *unattended != ask).then_some(Ok(()))),
            )
        }
        "sign-in" => {
            engine.send(Command::SignIn);
            wait(
                "sign-in",
                320,
                Box::new(|e| match e {
                    Event::SignInUrl { url } => {
                        println!("OPEN {url}");
                        let _ = std::io::stdout().flush();
                        None
                    }
                    Event::State { signed_in: true, user, .. } if !user.is_null() => Some(Ok(())),
                    _ => None,
                }),
            )
        }
        "devices" => {
            wait("the server connection", 30, Box::new(online))?;
            engine.send(Command::Devices);
            wait("the device list", 30, Box::new(|e| matches!(e, Event::Devices { .. }).then_some(Ok(()))))
        }
        "find" => {
            // Looks for computers on the network, or for one with this name.
            engine.send(Command::DirectSearch);
            let name = args.get(1).cloned();
            let wanted = move |items: &[remvanta_engine::Nearby]| match &name {
                Some(name) => items.iter().any(|one| one.name == *name),
                None => !items.is_empty(),
            };
            wait(
                "a computer on this network",
                15,
                Box::new(move |e| matches!(e, Event::DirectFound { items, .. } if wanted(items)).then_some(Ok(()))),
            )
        }
        "host" => {
            // Runs until it is stopped from outside. With --approve it says yes to
            // everything, which only a test may do.
            engine.send(Command::SetUnattended { enabled: unattended });
            if direct {
                if let Some(port) = direct_port {
                    engine.send(Command::DirectPort { port });
                }
                if let Some(password) = direct_password {
                    engine.send(Command::DirectPassword { password, forget: false });
                }
                engine.send(Command::DirectHost { enabled: true });
            }
            loop {
                if let Some(text) = commands.as_ref().and_then(|file| std::fs::read_to_string(file).ok()) {
                    let _ = commands.as_ref().map(std::fs::remove_file);
                    for line in text.lines().filter(|line| !line.trim().is_empty()) {
                        engine.send_json(line)?;
                    }
                }
                match events.recv_timeout(Duration::from_millis(300)) {
                    Ok(Event::SessionRequested { session_id, capabilities, .. }) if approve => {
                        engine.send(Command::Decide { session_id, approve: true, capabilities })
                    }
                    Ok(Event::Session { session_id, role, state, .. }) if role == "host" && state == "connected" => {
                        if let Some(file) = &offer_file {
                            engine.send(Command::FileSend { session_id, path: file.into() });
                        }
                    }
                    // The channel for files opens a moment after the session connects.
                    Ok(Event::File { session_id, error, .. }) if error == "not_ready" => {
                        if let Some(file) = &offer_file {
                            std::thread::sleep(Duration::from_millis(200));
                            engine.send(Command::FileSend { session_id, path: file.into() });
                        }
                    }
                    Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break Ok(()),
                }
            }
        }
        "connect" => {
            let to = args.get(1).context("connect DEVICE_ID, or --direct ADDRESS")?.clone();
            if !direct {
                wait("the server connection", 30, Box::new(online))?;
            }
            let mut capabilities = vec!["view".to_owned()];
            if control || keys.is_some() {
                capabilities.push("control".into());
            }
            if clipboard_file.is_some() {
                capabilities.push("clipboard".into());
            }
            if files_dir.is_some() {
                capabilities.push("files".into());
            }
            if hear {
                capabilities.push("audio".into());
            }
            if !direct {
                engine.send(Command::Connect { device_id: Uuid::parse_str(&to)?, capabilities, unattended, or_saved: None });
            } else if let Some(password) = direct_password {
                engine.send(Command::DirectConnect { address: to, password, capabilities });
            } else {
                // Saved earlier under this address: no password.
                let saved: Arc<Mutex<Option<Uuid>>> = Arc::default();
                let found = saved.clone();
                wait(
                    "the saved computers",
                    10,
                    Box::new(move |e| match e {
                        Event::Direct { saved, .. } => {
                            *found.lock().expect("saved") = saved.iter().find(|s| s.address == to).map(|s| s.device_id);
                            Some(Ok(()))
                        }
                        _ => None,
                    }),
                )?;
                if look {
                    // As with the app's page open: a saved computer may have a new address.
                    engine.send(Command::DirectSearch);
                    std::thread::sleep(Duration::from_secs(3));
                }
                let device_id = saved.lock().expect("saved").context("no computer is saved under this address")?;
                engine.send(Command::DirectOpen { device_id, capabilities });
            }
            let session: Arc<Mutex<Option<Uuid>>> = Arc::default();
            let found = session.clone();
            let wants_sound = hear;
            wait(
                "the session to connect",
                90,
                Box::new(move |e| match e {
                    // The server also passes on the end of an earlier session that this device
                    // missed. The core knows no role for that one, and it is not ours.
                    Event::Session { session_id, role, state, .. }
                        if state == "ended" && role.is_empty() && *found.lock().expect("session") != Some(*session_id) =>
                    {
                        None
                    }
                    Event::Session { session_id, state, reason, capabilities, .. } => {
                        *found.lock().expect("session") = Some(*session_id);
                        match state.as_str() {
                            // Asked for the sound and not given it: say so at once.
                            "connected" if wants_sound && !capabilities.iter().any(|c| c == "audio") => {
                                Some(Err(anyhow!("SOUND_NOT_GRANTED: this session may not hear the other computer")))
                            }
                            "connected" => Some(Ok(())),
                            "ended" => Some(Err(anyhow!("the session ended: {reason}"))),
                            _ => None,
                        }
                    }
                    _ => None,
                }),
            )?;
            let session_id = session.lock().expect("session").context("no session")?;
            if let Some(place) = display {
                // Ask for the screen in this place of the host's list, and wait until the
                // host says it shares that one.
                let chosen: Arc<Mutex<String>> = Arc::default();
                let found = chosen.clone();
                let mut outcome = wait(
                    "the host's list of screens",
                    20,
                    Box::new(move |e| match e {
                        Event::Displays { displays, .. } => Some(match displays.get(place) {
                            Some(display) => {
                                *found.lock().expect("display") = display.id.clone();
                                Ok(())
                            }
                            None => Err(anyhow!("DISPLAY_MISSING: the host has {} screens", displays.len())),
                        }),
                        Event::Session { session_id: id, state, reason, .. } if state == "ended" && *id == session_id => {
                            Some(Err(anyhow!("the session ended: {reason}")))
                        }
                        _ => None,
                    }),
                );
                if outcome.is_ok() {
                    let wanted = chosen.lock().expect("display").clone();
                    engine.send(Command::DisplaySelect { session_id, display_id: wanted.clone() });
                    outcome = wait(
                        "the host's other screen",
                        20,
                        Box::new(move |e| match e {
                            Event::Displays { current, .. } => (*current == wanted).then_some(Ok(())),
                            Event::Session { session_id: id, state, reason, .. } if state == "ended" && *id == session_id => {
                                Some(Err(anyhow!("the session ended: {reason}")))
                            }
                            _ => None,
                        }),
                    );
                }
                if let Err(error) = outcome {
                    engine.send(Command::End { session_id });
                    std::thread::sleep(Duration::from_millis(300));
                    engine.shutdown();
                    return Err(error);
                }
                // Pictures of the first screen that were still on their way do not count.
                std::thread::sleep(Duration::from_millis(700));
                frame_count.store(0, Ordering::Relaxed);
                *last_frame.lock().expect("frame") = None;
            }
            if control {
                for input in [
                    InputEvent::Move { x: 0.25, y: 0.75 },
                    InputEvent::Button { button: remvanta_engine::input::Button::Left, down: true, x: 0.25, y: 0.75 },
                    InputEvent::Button { button: remvanta_engine::input::Button::Left, down: false, x: 0.25, y: 0.75 },
                    InputEvent::Key { code: "KeyA".into(), down: true },
                    InputEvent::Key { code: "KeyA".into(), down: false },
                    InputEvent::Move { x: 7.0, y: 0.5 }, // out of range: must never arrive
                ] {
                    engine.send(Command::Input { session_id, input });
                }
            }
            // --keys "ControlLeft+AltLeft+Delete,wait:3000,Escape,click:0.5:0.02": presses each
            // group (down in order, up in reverse), waits where it says, in milliseconds, and
            // clicks where it says.
            for step in keys.as_deref().unwrap_or_default().split(',').filter(|step| !step.is_empty()) {
                if let Some(pause) = step.strip_prefix("wait:") {
                    std::thread::sleep(Duration::from_millis(pause.parse()?));
                    continue;
                }
                // "click:0.5:0.02" clicks there, as fractions of the picture.
                if let Some(place) = step.strip_prefix("click:") {
                    let (x, y) = place.split_once(':').context("click:X:Y")?;
                    let (x, y): (f64, f64) = (x.parse()?, y.parse()?);
                    for input in [
                        InputEvent::Move { x, y },
                        InputEvent::Button { button: remvanta_engine::input::Button::Left, down: true, x, y },
                        InputEvent::Button { button: remvanta_engine::input::Button::Left, down: false, x, y },
                    ] {
                        engine.send(Command::Input { session_id, input });
                        std::thread::sleep(Duration::from_millis(60));
                    }
                    continue;
                }
                let codes: Vec<&str> = step.split('+').collect();
                for (code, down) in codes.iter().map(|code| (code, true)).chain(codes.iter().rev().map(|code| (code, false))) {
                    engine.send(Command::Input { session_id, input: InputEvent::Key { code: code.to_string(), down } });
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
            if send_file.is_some() || receive_file {
                if let Some(file) = &send_file {
                    engine.send(Command::FileSend { session_id, path: file.into() });
                }
                // Waits for one file to finish, in either direction. An offered one is accepted.
                let deadline = Instant::now() + Duration::from_secs(60);
                let outcome = loop {
                    let Some(Ok(event)) = deadline.checked_duration_since(Instant::now()).map(|left| events.recv_timeout(left)) else {
                        break Err(anyhow!("timed out waiting for the file"));
                    };
                    match event {
                        Event::File { state, transfer_id, .. } if state == "offered" && transfer_id.starts_with("in-") => {
                            engine.send(Command::FileAccept { session_id, transfer_id });
                        }
                        Event::File { state, .. } if state == "done" => break Ok(()),
                        Event::File { error, .. } if error == "not_ready" => {
                            if let Some(file) = &send_file {
                                std::thread::sleep(Duration::from_millis(200));
                                engine.send(Command::FileSend { session_id, path: file.into() });
                            }
                        }
                        Event::File { state, error, .. } if state == "failed" || state == "cancelled" => {
                            break Err(anyhow!("FILE_{}", if error.is_empty() { "CANCELLED".to_owned() } else { error.to_uppercase() }));
                        }
                        Event::Session { session_id: id, state, reason, .. } if state == "ended" && id == session_id => {
                            break Err(anyhow!("the session ended: {reason}"));
                        }
                        _ => {}
                    }
                };
                if let Err(error) = outcome {
                    engine.send(Command::End { session_id });
                    std::thread::sleep(Duration::from_millis(300));
                    engine.shutdown();
                    return Err(error);
                }
            }
            if clipboard_send || clipboard_fetch {
                engine.send(if clipboard_send { Command::ClipboardSend { session_id } } else { Command::ClipboardFetch { session_id } });
                let outcome = wait(
                    "the clipboard answer",
                    20,
                    Box::new(|e| match e {
                        Event::Clipboard { error, .. } if error.is_empty() => Some(Ok(())),
                        Event::Clipboard { error, .. } => Some(Err(anyhow!("CLIPBOARD_{}", error.to_uppercase()))),
                        _ => None,
                    }),
                );
                if let Err(error) = outcome {
                    engine.send(Command::End { session_id });
                    std::thread::sleep(Duration::from_millis(300));
                    engine.shutdown();
                    return Err(error);
                }
            }
            if hear {
                // Waits until the other computer's sound is heard, and says what its pitch is.
                let pitch: Arc<Mutex<u32>> = Arc::default();
                let found = pitch.clone();
                let outcome = wait(
                    "the other computer's sound",
                    30,
                    Box::new(move |e| match e {
                        // The first look may fall on the moment the sound starts: take the next.
                        Event::Audio { playing: true, hertz, .. } => {
                            let mut pitch = found.lock().expect("pitch");
                            let settled = *pitch != 0 && pitch.abs_diff(*hertz) <= 3;
                            *pitch = *hertz;
                            settled.then_some(Ok(()))
                        }
                        Event::Session { session_id: id, state, reason, .. } if state == "ended" && *id == session_id => {
                            Some(Err(anyhow!("the session ended: {reason}")))
                        }
                        _ => None,
                    }),
                );
                if let Err(error) = outcome {
                    engine.send(Command::End { session_id });
                    std::thread::sleep(Duration::from_millis(300));
                    engine.shutdown();
                    return Err(error);
                }
                println!("{}", serde_json::json!({"result": "sound", "hertz": *pitch.lock().expect("pitch")}));
            }
            let started = Instant::now();
            while frame_count.load(Ordering::Relaxed) < frames_wanted {
                if started.elapsed() > Duration::from_secs(60) {
                    bail!("only {} of {frames_wanted} frames arrived in a minute", frame_count.load(Ordering::Relaxed));
                }
                if let Ok(Event::Session { session_id: id, state, reason, .. }) = events.recv_timeout(Duration::from_millis(100))
                    && state == "ended"
                    && id == session_id
                {
                    bail!("the session ended early: {reason}");
                }
            }
            // --stay N: keep watching for N more seconds. The session must not end and the
            // picture must keep coming.
            if stay > 0 {
                let until = Instant::now() + Duration::from_secs(stay);
                let (mut seen, mut checked) = (frame_count.load(Ordering::Relaxed), Instant::now());
                while Instant::now() < until {
                    if let Ok(Event::Session { session_id: id, state, reason, .. }) = events.recv_timeout(Duration::from_millis(100))
                        && state == "ended"
                        && id == session_id
                    {
                        bail!("the session ended while staying: {reason}");
                    }
                    if checked.elapsed() > Duration::from_secs(5) {
                        let now = frame_count.load(Ordering::Relaxed);
                        if now == seen {
                            bail!("no picture arrived for 5 seconds while staying");
                        }
                        (seen, checked) = (now, Instant::now());
                    }
                }
                println!("{}", serde_json::json!({"result": "stayed", "seconds": stay, "frames": frame_count.load(Ordering::Relaxed)}));
            }
            let seconds = started.elapsed().as_secs_f64();
            let mut distinct = 0;
            let mut picture = (0, 0);
            if let (Some(path), Some((width, height, rgba))) = (&snapshot, last_frame.lock().expect("frame").take()) {
                picture = (width, height);
                // A blank picture would mean capture was refused silently: count colours.
                let mut seen = std::collections::HashSet::new();
                for pixel in rgba.as_chunks::<4>().0.iter().step_by(97) {
                    seen.insert([pixel[0] >> 3, pixel[1] >> 3, pixel[2] >> 3]);
                }
                distinct = seen.len();
                let mut encoder = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), width, height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder.write_header()?.write_image_data(&rgba)?;
            }
            println!(
                "{}",
                serde_json::json!({"result": "frames", "frames": frame_count.load(Ordering::Relaxed), "seconds": seconds, "distinct_colours": distinct,
                    "width": picture.0, "height": picture.1})
            );
            engine.send(Command::End { session_id });
            std::thread::sleep(Duration::from_millis(500));
            Ok(())
        }
        other => Err(anyhow!("unknown action {other}")),
    };
    engine.shutdown();
    result
}
