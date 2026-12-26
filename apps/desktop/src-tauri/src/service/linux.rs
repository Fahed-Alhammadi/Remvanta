//! The Linux side of the system service: what needs Linux itself. The decisions are in
//! `service.rs` and `seat.rs`; this file carries them out.
//!
//! The service is a systemd unit that runs as root. It keeps one helper alive on the X
//! screen that is in front: the sign-in screen's, then a signed-in person's. The helper is
//! the host. Only X11 screens can be shared (see `seat.rs`).

use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use remvanta_engine::{AudioMode, ClipboardMode, Config, Front, InputMode, UpdateConfig, Uuid};

use super::direct;
use super::seat::{self, Change, Facts, Screen};
use super::{Status, VERSION, Word, host, x11};
use crate::paths::DEV;
use crate::trial::{self, Verdict};

/// Set in a service that is being tried, and in its helper: they work in the folder of the
/// trial and touch nothing of the installed service's.
static TRIAL: OnceLock<PathBuf> = OnceLock::new();

pub fn real_state_dir() -> PathBuf {
    seat::state_dir(DEV)
}

fn state_dir() -> PathBuf {
    TRIAL.get().map_or_else(real_state_dir, |trial| trial::copied_state(trial))
}

fn status_dir() -> PathBuf {
    TRIAL.get().map_or_else(|| seat::status_dir(DEV), |trial| trial.join("status"))
}

/// Goes on inside the trial's folder, which the installed service made. Every folder on the
/// way to it must be root's own.
fn enter_trial() -> Result<(), String> {
    let real = real_state_dir();
    let trial = super::trial_folder(&real);
    for folder in [&real, &real.join("service"), &trial, &trial::copied_state(&trial)] {
        trusted(folder)?;
    }
    TRIAL.set(trial).map_err(|_| "twice".to_owned())
}

fn status_file() -> PathBuf {
    status_dir().join("status.json")
}

fn busy_note() -> PathBuf {
    state_dir().join("busy")
}

fn unit_file() -> PathBuf {
    Path::new("/etc/systemd/system").join(seat::unit_name(DEV))
}

/// Runs the role and gives the process's exit code.
pub fn run(word: Word) -> i32 {
    match word {
        Word::App => 0,
        Word::Firewall(_) => told(Err("This is for Windows. On Linux open the port in your firewall.".into())),
        Word::Wrong(text) => told(Err(text.into())),
        _ if !is_root() => told(Err("This needs root. Start it with sudo.".into())),
        // Neither role goes on with a folder somebody else may have prepared.
        Word::Trial => tried(),
        Word::Helper if std::env::args().any(|word| word == super::TRIAL_HELPER) => match enter_trial() {
            Ok(()) => helper(),
            Err(error) => told(Err(error)),
        },
        Word::Service | Word::Helper if make_dir(&state_dir(), 0o700).is_err() => 1,
        Word::Service => service(),
        Word::Helper => helper(),
        word => administrator(word),
    }
}

/// An administrator's command: for the app that waits at the other end of its input and
/// output, or for a person at a terminal.
fn administrator(word: Word) -> i32 {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(name) = direct::talk_name(&arguments) {
        return match open_talk(&name) {
            Ok(mut talk) => direct::attend(word, &mut talk, carry, |line| direct::change(&state_dir(), line)),
            Err(error) => told(Err(error)),
        };
    }
    if word == Word::Direct {
        direct::serve(&state_dir(), &mut stdio());
        return 0;
    }
    told(carry(word))
}

fn carry(word: Word) -> Result<String, String> {
    match word {
        Word::Install => install(),
        Word::Uninstall => uninstall(),
        Word::Join { server, name } => join(&server, name.as_deref(), asks()),
        Word::Unattended(on) => set("unattended", on),
        Word::Files(on) => set("files", on),
        Word::Leave => leave(),
        // An address that cannot work is refused before anything is set up.
        Word::Setup { server: Some(server), name } => {
            super::can_be_asked(&server, waits())?;
            let new = !serving();
            let installed = install()?;
            if new && super::left_behind(&std::fs::read_to_string(state_dir().join("identity.json")).unwrap_or_default(), &server) {
                // Without this the PC would be shared by nobody: the service is somewhere else, or nowhere.
                if let Err(why) = leave() {
                    let _ = uninstall();
                    return Err(why);
                }
            }
            join(&server, name.as_deref(), asks()).map(|added| format!("{installed}\n{added}"))
        }
        Word::Setup { server: None, .. } => install(),
        _ => Ok(String::new()),
    }
}

fn stdio() -> direct::Talk {
    direct::Talk { hears: Box::new(std::io::stdin().lock()), says: Box::new(std::io::stdout()) }
}

/// pkexec leaves the program its input and output, and the app is at the other end.
fn open_talk(_name: &str) -> Result<direct::Talk, String> {
    Ok(stdio())
}

/// Starts one of the administrator's commands and talks with it. `service`: with the
/// service's own program, else with this very one. The system asks for an administrator.
pub fn converse<T>(service: bool, words: &str, talk: impl FnOnce(&mut direct::Talk) -> Result<T, String>) -> Result<T, String> {
    let program = if service {
        let folder = seat::program_dir(DEV);
        seat::program(&folder, folder.join("AppRun").exists())
    } else {
        own_program()?
    };
    let command = seat::as_administrator(&program, &format!("{words} --talk=-"));
    let mut asked = Program::new(&command[0]).args(&command[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|_| {
        format!("This needs an administrator, and this PC has no pkexec to ask one. In a terminal: sudo \"{}\" {words}", program.display())
    })?;
    let (Some(says), Some(hears)) = (asked.stdin.take(), asked.stdout.take()) else { return Err("no way to talk to the program".into()) };
    let mut both = direct::Talk { hears: Box::new(std::io::BufReader::new(hears)), says: Box::new(says) };
    // The first thing it says is whether its own command worked. When it says nothing at all it
    // may never have run: the system's question was refused.
    let first = both.answer();
    let silent = first.as_ref().is_err_and(|error| error == direct::STOPPED);
    let result = first.and_then(|_| talk(&mut both));
    drop(both);
    let ended = asked.wait().ok().and_then(|status| status.code());
    match seat::refusal(ended).filter(|_| silent) {
        Some(why) => Err(why.into()),
        None => result,
    }
}

/// An administrator's command says what happened, in the terminal it was typed in.
fn told(result: Result<String, String>) -> i32 {
    match result {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(text) => {
            eprintln!("{text}");
            1
        }
    }
}

fn is_root() -> bool {
    std::fs::read_to_string("/proc/self/status").ok().and_then(|status| seat::acting_user(&status)) == Some(0)
}

/// Whether this command waits until the PC is added, and can ask whoever started it.
fn waits() -> bool {
    !std::env::args().any(|word| word == super::NO_WAIT)
}

fn asks() -> bool {
    super::asks(&std::env::args().collect::<Vec<_>>())
}

// ---------------------------------------------------------------- folders

fn trusted(folder: &Path) -> Result<(), String> {
    let about = std::fs::symlink_metadata(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    seat::folder_trusted(about.is_dir(), about.file_type().is_symlink(), about.uid(), about.mode())
        .map_err(|why| format!("{} cannot be used: {why}", folder.display()))
}

/// Makes a folder of root's own with these rights, or checks the one that is there.
fn make_dir(folder: &Path, mode: u32) -> Result<(), String> {
    if std::fs::symlink_metadata(folder).is_err() {
        std::fs::DirBuilder::new().recursive(true).mode(mode).create(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        // The rights asked for, whatever this process's mask took away.
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    trusted(folder)
}

/// A program root starts runs with the system's own folders to look in and nothing else of
/// what this process was given: no setting of whoever called it reaches it.
fn plain(program: &mut Program) -> &mut Program {
    program.env_clear().env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
}

fn tool(name: &str, arguments: &[&str]) -> Result<String, String> {
    let output = plain(Program::new(name).args(arguments)).stdin(Stdio::null()).output().map_err(|e| format!("{name}: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() {
        Ok(text)
    } else {
        Err(format!("{name} {}: {}", arguments.first().unwrap_or(&""), String::from_utf8_lossy(&output.stderr).trim()))
    }
}

// ---------------------------------------------------------------- for the app

/// Whether the service is set up on this computer.
pub fn installed() -> bool {
    unit_file().exists()
}

/// Whether the service runs, and whether it starts with the computer, as any user may see it.
pub fn alive() -> (bool, bool) {
    let wanted = Path::new("/etc/systemd/system/multi-user.target.wants").join(seat::unit_name(DEV));
    let pid = std::fs::read_to_string(seat::status_dir(DEV).join("service.pid")).ok().and_then(|text| text.trim().parse::<i32>().ok());
    (pid.is_some_and(is_service), std::fs::symlink_metadata(wanted).is_ok())
}

/// The number may belong to another program by now, so its words are looked at. Where the system
/// hides the processes of others, that there is one must do.
fn is_service(pid: i32) -> bool {
    // SAFETY: signal 0 is never sent; it only asks whether there is such a process.
    let there = pid > 1 && (unsafe { libc::kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM));
    there && std::fs::read(Path::new("/proc").join(pid.to_string()).join("cmdline")).map_or(true, |line| seat::is_service(&line))
}

/// Why the service cannot be set up here from the app's window, or empty.
pub fn lacks() -> &'static str {
    let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let wayland = set("WAYLAND_DISPLAY").is_some() || set("XDG_SESSION_TYPE").is_some_and(|kind| kind == "wayland");
    seat::lacks(Path::new("/run/systemd/system").is_dir(), wayland, has_pkexec())
}

fn has_pkexec() -> bool {
    on_this_pc("pkexec")
        || std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join("pkexec").is_file()))
}

/// The version of the service's own program, if it is there.
pub fn installed_version() -> Option<String> {
    seat::version_in(&std::fs::read(seat::program(&seat::program_dir(DEV), false)).ok()?)
}

/// What the service says about itself, for the app. None when it has not said anything.
pub fn read_status() -> Option<Status> {
    serde_json::from_slice(&std::fs::read(status_file()).ok()?).ok()
}

fn as_administrator(program: &Path, words: &str) -> Result<(), String> {
    let command = seat::as_administrator(program, words);
    let mut asked = Program::new(&command[0]).args(&command[1..]).stdin(Stdio::null()).spawn().map_err(|_| {
        format!("This needs an administrator, and this PC has no pkexec to ask one. In a terminal: sudo \"{}\" {words}", program.display())
    })?;
    // It ends when the administrator has answered and the command is done: nothing of it stays.
    std::thread::spawn(move || {
        let _ = asked.wait();
    });
    Ok(())
}

/// Starts one of the administrator's commands with the service's own program, which only
/// root can change. The system asks for an administrator.
pub fn elevate(words: &str) -> Result<(), String> {
    let folder = seat::program_dir(DEV);
    as_administrator(&seat::program(&folder, folder.join("AppRun").exists()), words)
}

/// The file this app was started from: the package itself when it runs from one.
fn own_program() -> Result<PathBuf, String> {
    match std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|file| file.is_file()) {
        Some(package) => Ok(package),
        None => std::env::current_exe().map_err(|e| e.to_string()),
    }
}

// ---------------------------------------------------------------- the administrator's commands

/// Takes a packaged app apart into `into`, which is made new, and gives the folder with
/// the program in it. The package's own first part does this; no mounting is needed.
fn unpack(package: &Path, into: &Path) -> Result<PathBuf, String> {
    let _ = std::fs::remove_dir_all(into);
    std::fs::DirBuilder::new().mode(0o700).create(into).map_err(|e| format!("{}: {e}", into.display()))?;
    let done = plain(&mut Program::new(package))
        .arg("--appimage-extract")
        .current_dir(into)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("{}: {e}", package.display()))?;
    let folder = into.join("squashfs-root");
    if !done.success() || !seat::program(&folder, true).is_file() || !seat::program(&folder, false).is_file() {
        return Err(format!("{} could not be taken apart", package.display()));
    }
    // Whatever rights the package gave its files: nobody but root changes the service's.
    tool("chmod", &["-R", "go-w", &folder.to_string_lossy()])?;
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    Ok(folder)
}

/// Exchanges two folders in one step: no moment has none of them. Not every file system can.
fn exchange(one: &Path, other: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let text = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes());
    let (Ok(one), Ok(other)) = (text(one), text(other)) else { return false };
    // SAFETY: both paths end in zero and live through the call.
    unsafe { libc::renameat2(libc::AT_FDCWD, one.as_ptr(), libc::AT_FDCWD, other.as_ptr(), libc::RENAME_EXCHANGE) == 0 }
}

/// Everything written so far is on the disk of `folder` after this.
fn on_the_disk(folder: &Path) {
    use std::os::fd::AsRawFd;
    if let Ok(folder) = std::fs::File::open(folder) {
        // SAFETY: the file is open for the whole call.
        unsafe { libc::syncfs(folder.as_raw_fd()) };
    }
}

/// Puts `new` where the service's program lives, keeping the one that was there as `.old`
/// until the next start.
fn put_in_place(new: &Path) -> Result<(), String> {
    let folder = seat::program_dir(DEV);
    let old = folder.with_extension("old");
    let _ = std::fs::remove_dir_all(&old);
    // A power cut after the exchange must not find half a program.
    on_the_disk(new);
    if exchange(new, &folder) {
        let _ = std::fs::rename(new, &old);
        on_the_disk(folder.parent().unwrap_or(&folder));
        return Ok(());
    }
    let had = folder.exists();
    if had {
        std::fs::rename(&folder, &old).map_err(|e| format!("move the old program away: {e}"))?;
    }
    if let Err(error) = std::fs::rename(new, &folder) {
        if had {
            let _ = std::fs::rename(&old, &folder);
        }
        return Err(format!("put the program in place: {error}"));
    }
    Ok(())
}

/// Where the system keeps its programs: the same folders `plain` lets a program look in.
fn on_this_pc(name: &str) -> bool {
    ["/usr/sbin", "/usr/bin", "/sbin", "/bin"].iter().any(|folder| Path::new(folder).join(name).is_file())
}

/// Copies the program this was started from into `scratch`, for the service.
fn own_copy(own: &Path, scratch: &Path) -> Result<PathBuf, String> {
    if let Some(package) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|file| file.is_file()) {
        return unpack(&package, scratch);
    }
    // A program that is no package (a development build): it runs with this PC's own libraries.
    let _ = std::fs::remove_dir_all(scratch);
    let bin = seat::program(scratch, false);
    std::fs::DirBuilder::new().recursive(true).mode(0o755).create(bin.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
    std::fs::copy(own, &bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    Ok(scratch.to_owned())
}

fn install() -> Result<String, String> {
    let lacks: Vec<&str> = ["systemctl", "loginctl", "chmod"].into_iter().filter(|name| !on_this_pc(name)).collect();
    // The folder systemd itself makes when it is what started the system (sd_booted).
    seat::can_be_set_up(Path::new("/run/systemd/system").is_dir(), &lacks)?;
    let unit = seat::unit_name(DEV);
    let folder = seat::program_dir(DEV);
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    // Not the folder of the service's own updates: it still runs while this one is filled.
    let scratch = folder.with_extension("setup");
    let newer = || installed() && !own.starts_with(&folder) && super::keeps_program(installed_version().as_deref(), VERSION);
    let start = || {
        trusted(&folder)?;
        tool("systemctl", &["enable", unit])?;
        tool("systemctl", &["start", unit]).map(drop)
    };
    let stays = format!("The Remvanta service is running ({unit}). Its program is newer than this one and stays.");
    if newer() {
        start()?;
        return Ok(stays);
    }
    let old = folder.with_extension("old");
    // The service that is there, to be as it was again when something fails.
    let (before, alive) = (std::fs::read(unit_file()).ok(), alive());
    let moved = std::cell::Cell::new(false);
    let done = super::exchange_program(
        || {
            make_dir(&state_dir(), 0o700)?;
            make_dir(&seat::files_dir(DEV), 0o755)?;
            // Started from the service's own copy, it is in place already.
            if own.starts_with(&folder) { Ok(None) } else { own_copy(&own, &scratch).map(Some) }
        },
        || {
            if before.is_some() {
                let _ = tool("systemctl", &["stop", unit]);
            }
            let _ = std::fs::remove_dir_all(&old);
        },
        newer,
        start,
        |ready| {
            if let Some(ready) = ready {
                super::old_is_gone(&old)?;
                moved.set(true);
                put_in_place(&ready)?;
            }
            trusted(&folder)?;
            let program = seat::program(&folder, folder.join("AppRun").exists());
            std::fs::write(unit_file(), seat::unit(&program)).map_err(|e| format!("{}: {e}", unit_file().display()))?;
            tool("systemctl", &["daemon-reload"])?;
            tool("systemctl", &["enable", unit])?;
            tool("systemctl", &["restart", unit]).map(drop)
        },
        || {
            let Some(text) = &before else {
                // There was none: a half of one would only be in the way.
                let _ = uninstall();
                return;
            };
            super::bring_back(moved.get(), &folder, &old, &scratch, |from, to| std::fs::rename(from, to));
            let _ = std::fs::write(unit_file(), text);
            let _ = tool("systemctl", &["daemon-reload"]);
            if alive.0 || alive.1 {
                let _ = tool("systemctl", &["restart", unit]);
            }
        },
    );
    // Where nothing could be put back it is the only program left.
    if before.is_none() || folder.exists() {
        let _ = std::fs::remove_dir_all(&scratch);
    }
    let kept = done?;
    let _ = std::fs::remove_dir_all(&old);
    if kept {
        return Ok(stays);
    }
    let done = format!("The Remvanta service is installed and running ({unit}).");
    Ok(match seat::no_screen_note(on_this_pc("Xorg") || on_this_pc("X"), on_this_pc("apt")) {
        Some(note) => format!("{done}\n{note}"),
        None => done,
    })
}

fn uninstall() -> Result<String, String> {
    let unit = seat::unit_name(DEV);
    if installed() {
        let _ = tool("systemctl", &["disable", "--now", unit]);
        std::fs::remove_file(unit_file()).map_err(|e| format!("{}: {e}", unit_file().display()))?;
        let _ = tool("systemctl", &["daemon-reload"]);
    }
    let folder = seat::program_dir(DEV);
    for left in ["old", "new", "setup"] {
        let _ = std::fs::remove_dir_all(folder.with_extension(left));
    }
    for gone in [folder, seat::status_dir(DEV)] {
        let _ = std::fs::remove_dir_all(gone);
    }
    Ok(format!(
        "The Remvanta service is removed. This PC's identity stays in {}, and files it received in {}.",
        state_dir().display(),
        seat::files_dir(DEV).display()
    ))
}

/// Whether a service answers on this computer: set up, or started by hand.
fn serving() -> bool {
    let running = || {
        let pid = std::fs::read_to_string(seat::status_dir(DEV).join("service.pid")).ok()?;
        Path::new("/proc").join(pid.trim()).exists().then_some(())
    };
    installed() || running().is_some()
}

fn join(server: &str, name: Option<&str>, ask: bool) -> Result<String, String> {
    if !serving() {
        return Err("Install the service first: sudo remvanta service-install".into());
    }
    host::join(&state_dir(), server, name, ask, waits(), host::same_code_typed)
}

fn set(what: &str, on: bool) -> Result<String, String> {
    if !serving() {
        return Err("Install the service first: sudo remvanta service-install".into());
    }
    host::set(&state_dir(), what, on, || host::stands(read_status().as_ref(), what, on), Duration::from_secs(15))
}

fn leave() -> Result<String, String> {
    if !serving() {
        return Err("There is no Remvanta service on this PC.".into());
    }
    host::leave(&state_dir(), || read_status().is_some_and(|status| status.enrolled), Duration::from_secs(20))
}

// ---------------------------------------------------------------- the screen in front

/// What the system says about a process: who runs it, whether its program is the system's
/// own, and which terminal it holds.
fn facts(process: &Path, auth: Option<&Path>) -> Option<Facts> {
    let owner = seat::real_user(&std::fs::read_to_string(process.join("status")).ok()?)?;
    let program = std::fs::read_link(process.join("exe")).ok()?;
    // Read through the process, so it is the file that really runs, wherever it was moved.
    let file = std::fs::metadata(process.join("exe")).ok()?;
    let program_trusted = file.uid() == 0 && file.mode() & 0o022 == 0 && program.is_absolute();
    let links: Vec<String> = std::fs::read_dir(process.join("fd"))
        .ok()?
        .flatten()
        .filter_map(|file| Some(std::fs::read_link(file.path()).ok()?.to_string_lossy().into_owned()))
        .collect();
    let terminal =
        seat::vt_of_links(&links).or_else(|| std::fs::read_to_string(process.join("stat")).ok().and_then(|stat| seat::vt_of_stat(&stat)));
    // The path itself, not what a link there leads to; a file that is gone is nobody's.
    let named =
        auth.map(|path| std::fs::symlink_metadata(path).map(|about| (about.file_type().is_file(), about.uid())).unwrap_or((false, 0)));
    Some(Facts {
        owner,
        program: program.file_name()?.to_string_lossy().into_owned(),
        program_trusted,
        terminal,
        display: display_of(process),
        auth_trusted: seat::auth_trusted(named, owner),
    })
}

/// The display a process listens on itself, whatever its command line says.
fn display_of(process: &Path) -> Option<u32> {
    let inodes: Vec<u64> = std::fs::read_dir(process.join("fd"))
        .ok()?
        .flatten()
        .filter_map(|file| std::fs::read_link(file.path()).ok()?.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok())
        .collect();
    seat::display_of_sockets(&std::fs::read_to_string("/proc/net/unix").ok()?, &inodes)
}

fn x_servers() -> Vec<seat::XServer> {
    let Ok(processes) = std::fs::read_dir("/proc") else { return Vec::new() };
    processes
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let process = entry.path();
            let name = std::fs::read_to_string(process.join("comm")).ok()?;
            let line = std::fs::read(process.join("cmdline")).ok()?;
            let arguments: Vec<String> = line
                .split(|byte| *byte == 0)
                .filter(|part| !part.is_empty())
                .map(|part| String::from_utf8_lossy(part).into_owned())
                .collect();
            let claimed = seat::x_server(pid, name.trim(), &arguments)?;
            let facts = facts(&process, claimed.auth.as_deref())?;
            seat::settle(claimed, &facts)
        })
        .collect()
}

fn screen_in_front() -> Option<Screen> {
    let active = std::fs::read_to_string("/sys/class/tty/tty0/active").ok().and_then(|text| seat::active_vt(&text));
    seat::on_screen(active, &x_servers())
}

// ---------------------------------------------------------------- updates

/// Where updates come from. A development build never asks the real feed by itself: it
/// looks only where a test told it to, in a file only root can write.
fn update_config(folder: &Path) -> Option<UpdateConfig> {
    if !DEV {
        return Some(UpdateConfig::released());
    }
    let text = std::fs::read_to_string(folder.join("update-test.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(UpdateConfig { feed: value["feed"].as_str()?.into(), public_key: value["public_key"].as_str()?.into(), executable: None })
}

/// A new version that is ready to be tried: its number and the folder with its program.
type Ready = (String, PathBuf);

/// Left by the thread that looks for updates for the service's own loop, which owns the
/// helper and must stop it for a trial.
static READY: super::Slot<Ready> = super::Slot::new();

/// Looks for a newer version and takes the program out of its signed package, next to this
/// one's.
fn fetch_update() -> Result<Option<Ready>, String> {
    let program = seat::program_dir(DEV);
    // Only a program that came out of a package can be replaced by one.
    if !seat::program(&program, true).is_file() {
        return Ok(None);
    }
    let folder = state_dir().join("service");
    let Some(config) = update_config(&folder) else { return Ok(None) };
    let taken = folder.join("updated-to");
    let before = std::fs::read_to_string(&taken).ok();
    let tries = trial::remembered(&folder);
    let wanted = |offered: &str| super::worth_taking(offered, before.as_deref()) && trial::may_try(tries.as_ref(), offered, trial::now());
    let Some((version, package)) = remvanta_engine::update::fetch(&config, VERSION, wanted).map_err(|e| format!("{e:#}"))? else {
        return Ok(None);
    };
    // Next to the program's folder, so that putting it in place is a rename.
    let work = program.with_extension("new");
    let _ = std::fs::remove_dir_all(&work);
    let file = state_dir().join("service").join("update.AppImage");
    std::fs::write(&file, package).map_err(|e| e.to_string())?;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    let unpacked = unpack(&file, &work);
    let _ = std::fs::remove_file(&file);
    let unpacked = unpacked.inspect_err(|error| {
        remvanta_engine::note(&format!("service: version {version} could not be unpacked: {error}"));
        trial::postpone(&folder, &version, false);
    })?;
    // The signature covers the file, not the number the feed gave it: the program says itself
    // which version it is.
    let inside = std::fs::read(seat::program(&unpacked, false)).ok().and_then(|bytes| seat::version_in(&bytes));
    if let Err(refused) = super::swap_allowed(&version, inside.as_deref(), VERSION) {
        let _ = std::fs::remove_dir_all(&work);
        return Err(refused);
    }
    Ok(Some((version, unpacked)))
}

/// Ends a helper that a broken version left behind. Only a process that runs from the folder
/// of the version that was tried: the number may belong to another one by now.
fn end_left_helper(trial: &Path, tried: &Path) {
    let Some(pid) = std::fs::read_to_string(trial::helper_pid(trial)).ok().and_then(|text| text.parse::<i32>().ok()) else { return };
    let runs = || std::fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|program| program.starts_with(tried));
    // It looks four times a second whether it should end.
    std::thread::sleep(Duration::from_secs(1));
    if pid > 1 && runs() {
        // SAFETY: a plain call with two numbers.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

/// What can fail on this PC itself, with the helper still running.
fn prepare_trial(version: &str) -> Result<(), String> {
    let (state, folder) = (state_dir(), state_dir().join("service"));
    let trial = super::trial_folder(&state);
    trial::make_folder(&trial)
        .map_err(|e| format!("{}: {e}", trial.display()))
        .and_then(|()| trial::prepare(&trial, &state, &folder, version))
        .inspect_err(|_| {
            trial::remove_folder(&trial);
            trial::postpone(&folder, version, false);
        })
}

/// Tries the new version with the helper of this one stopped, and puts it in place when it
/// works. Says whether that happened.
fn try_and_install((version, unpacked): Ready, needs: trial::Needs) -> Result<bool, String> {
    let (state, folder) = (state_dir(), state_dir().join("service"));
    let trial = super::trial_folder(&state);
    let mut program = Program::new(seat::program(&unpacked, true));
    // As systemd starts it: nothing of the installed package may stand in for what it lacks.
    let own = std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)));
    program.env_clear().envs(trial::environment(own, seat::program_dir(DEV).to_str())).arg(super::TRIAL);
    let verdict = trial::run(&mut program, &trial, &folder, &version, needs, &|| false);
    end_left_helper(&trial, &unpacked);
    trial::remove_folder(&trial);
    if verdict != Verdict::Works {
        return Ok(false);
    }
    put_in_place(&unpacked)?;
    let _ = std::fs::write(folder.join("updated-to"), &version);
    remvanta_engine::note(&format!("service: version {version} is in place, starting again as it"));
    Ok(true)
}

/// A screen that can be shared is in front, as the service's loop last saw it.
static SCREEN: AtomicBool = AtomicBool::new(false);
/// A service that is being tried is told to end: it ends its helper first.
static STOP: AtomicBool = AtomicBool::new(false);

/// How long ago a helper last did its work on this PC.
fn helper_ran() -> Option<Duration> {
    let written = std::fs::metadata(state_dir().join("service").join("helper-ran")).and_then(|about| about.modified()).ok()?;
    Some(written.elapsed().unwrap_or_default())
}

fn serve_updates() {
    std::thread::spawn(|| {
        let mut looked: Option<Instant> = None;
        loop {
            let waits = super::waits_for_screen(SCREEN.load(Ordering::SeqCst), helper_ran());
            let waits = waits || READY.taken();
            if !waits && super::update_now(busy_note().exists(), looked.map(|at| at.elapsed())) {
                looked = Some(Instant::now());
                match fetch_update() {
                    Ok(Some(ready)) => READY.put(ready),
                    Ok(None) => {}
                    Err(error) => remvanta_engine::note(&format!("service: the update was not installed: {error}")),
                }
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}

// ---------------------------------------------------------------- the service

struct Helper {
    child: Child,
    screen: Screen,
    started: Instant,
}

impl Helper {
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_helper(screen: &Screen) -> Result<Helper, String> {
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut helper = Program::new(own);
    helper
        .arg("helper")
        .args(TRIAL.get().map(|_| super::TRIAL_HELPER))
        .env("DISPLAY", &screen.display)
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null());
    match &screen.auth {
        Some(file) => helper.env("XAUTHORITY", file),
        None => helper.env_remove("XAUTHORITY"),
    };
    let child = helper.spawn().map_err(|e| e.to_string())?;
    if let Some(trial) = TRIAL.get() {
        let _ = std::fs::write(trial::helper_pid(trial), child.id().to_string());
    }
    Ok(Helper { child, screen: screen.clone(), started: Instant::now() })
}

/// Tells the app that nobody can connect now, and why, when no helper runs to say it.
fn tell_no_screen(told: &mut bool) {
    if *told {
        return;
    }
    let status = Status { online: false, connected: Vec::new(), no_screen: true, ..read_status().unwrap_or_default() };
    *told = host::write_status(&status_file(), &status);
}

/// This program is not installed yet: the service that is started it as its child, to see
/// whether it works on this PC.
fn tried() -> i32 {
    if let Err(error) = enter_trial() {
        return told(Err(error));
    }
    trial::stay(|| STOP.store(true, Ordering::SeqCst));
    service()
}

fn service() -> i32 {
    if TRIAL.get().is_none() {
        for_everyone_to_start(&seat::program_dir(DEV));
    }
    let state = state_dir();
    if let Err(why) = make_dir(&status_dir(), 0o755) {
        eprintln!("{why}");
        return 1;
    }
    remvanta_engine::log_to(&state.join("service"));
    remvanta_engine::note(&format!("service: {VERSION} started"));
    let _ = std::fs::write(status_dir().join("service.pid"), std::process::id().to_string());
    let _ = std::fs::remove_file(busy_note());
    if TRIAL.get().is_none() {
        // Made again if an administrator took it away; without it no file is taken.
        let _ = make_dir(&seat::files_dir(DEV), 0o755);
        // What an update, a trial or an install that was cut short left behind.
        for left in ["old", "new"] {
            let _ = std::fs::remove_dir_all(seat::program_dir(DEV).with_extension(left));
        }
        let folder = state.join("service");
        trial::settle(&folder, &folder, VERSION);
        serve_updates();
    }

    let mut helper: Option<Helper> = None;
    let mut failures = 0u32;
    let mut not_before = Instant::now();
    let mut told_no_screen = false;
    loop {
        if STOP.load(Ordering::SeqCst) {
            if let Some(helper) = helper.take() {
                helper.stop();
            }
            return 0;
        }
        let alive = helper.as_mut().is_some_and(Helper::alive);
        let front = screen_in_front();
        // The screen may have gone away since the download began.
        let waits = super::waits_for_screen(front.is_some(), helper_ran());
        if waits {
            READY.wait_again();
        }
        let ready = READY.take(|waited| !waits && super::settled(alive, read_status().as_ref(), waited));
        // Someone may have connected during the download. The next look takes it.
        if let Some(ready) = ready.filter(|_| !busy_note().exists()) {
            let patient = !trial::long_known(trial::remembered(&state.join("service")).as_ref(), &ready.0, trial::now());
            let needs = super::needs(alive, front.is_some() && patient, read_status().as_ref());
            let tried = prepare_trial(&ready.0).and_then(|()| {
                if let Some(helper) = helper.take() {
                    helper.stop();
                }
                try_and_install(ready, needs)
            });
            match tried {
                // systemd starts the service again, as the new program.
                Ok(true) => return 1,
                Ok(false) => {}
                Err(error) => remvanta_engine::note(&format!("service: the update was not installed: {error}")),
            }
            let _ = std::fs::remove_dir_all(seat::program_dir(DEV).with_extension("new"));
        }
        READY.done();
        if helper.as_mut().is_some_and(|helper| !helper.alive()) {
            let ended = helper.take().expect("just seen");
            failures = if ended.started.elapsed() < Duration::from_secs(20) { failures + 1 } else { 0 };
            not_before = Instant::now() + super::wait_before_start(failures);
            remvanta_engine::note(&format!("service: the helper on screen {} ended", ended.screen.display));
        }
        SCREEN.store(front.is_some(), Ordering::SeqCst);
        if alive && TRIAL.get().is_none() && helper_ran().is_none_or(|last| last > Duration::from_secs(60 * 60)) {
            let _ = std::fs::write(state_dir().join("service").join("helper-ran"), "");
        }
        match seat::change(front.as_ref(), helper.as_ref().map(|helper| &helper.screen)) {
            Change::Nothing => {}
            Change::Stop => {
                if let Some(helper) = helper.take() {
                    remvanta_engine::note(&format!(
                        "service: screen {} is no longer in front, its helper is stopped",
                        helper.screen.display
                    ));
                    helper.stop();
                }
                let _ = std::fs::remove_file(busy_note());
            }
            Change::Start if Instant::now() >= not_before => match start_helper(front.as_ref().expect("a screen to start on")) {
                Ok(started) => {
                    remvanta_engine::note(&format!("service: a helper is started on screen {}", started.screen.display));
                    helper = Some(started);
                    told_no_screen = false;
                }
                Err(error) => {
                    failures += 1;
                    not_before = Instant::now() + super::wait_before_start(failures);
                    remvanta_engine::note(&format!("service: the helper could not be started: {error}"));
                }
            },
            Change::Start => {}
        }
        if helper.is_none() && front.is_none() {
            tell_no_screen(&mut told_no_screen);
        }
        if let Some(trial) = TRIAL.get() {
            let alive = helper.as_mut().is_some_and(Helper::alive);
            // Its helper's word, not the one this loop leaves when no helper runs.
            let status = read_status().filter(|status| !status.version.is_empty());
            trial::tell(trial, &super::works(VERSION, alive, front.is_some(), status.as_ref()));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

// ---------------------------------------------------------------- the helper

/// Whether a signed-in person's own desktop is in front, unlocked: what the system's login
/// service says, asked at most once a second.
fn own_desk() -> bool {
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut last = LAST.lock().expect("own desk");
    if let Some((at, answer)) = *last
        && at.elapsed() < Duration::from_secs(1)
    {
        return answer;
    }
    // A lock screen that tells the login service nothing still takes the keyboard for itself.
    let answer = seat::own_desk(session_in_front().as_ref()) && !x11::keyboard_taken();
    *last = Some((Instant::now(), answer));
    answer
}

fn session_in_front() -> Option<seat::Session> {
    // A test in a container has no login service: a file only root can write stands in.
    if DEV && let Ok(text) = std::fs::read_to_string(state_dir().join("service").join("desk-test")) {
        return Some(seat::session(&text));
    }
    let id = seat::active_session(&tool("loginctl", &["show-seat", "seat0", "-p", "ActiveSession"]).ok()?)?;
    Some(seat::session(&tool("loginctl", &["show-session", &id, "-p", "Class", "-p", "LockedHint", "-p", "User"]).ok()?))
}

/// What the helper needs from the screen it runs on.
struct Desk {
    strip: x11::Strip,
    /// The service that started this helper.
    service: u32,
}

impl host::Seat for Desk {
    fn banner(&self, text: Option<String>) {
        self.strip.show(text);
    }

    fn banner_clicked(&self) -> bool {
        self.strip.clicked()
    }

    fn own_desk(&self) -> bool {
        own_desk()
    }

    fn ask(&self, session_id: Uuid, text: String, answers: mpsc::Sender<(Uuid, bool)>) {
        std::thread::spawn(move || {
            let _ = answers.send((session_id, x11::ask(&text, Duration::from_secs(50))));
        });
    }

    fn gone(&self) -> bool {
        std::os::unix::process::parent_id() != self.service
    }
}

/// The worker for files of the person signed in at the screen. The helper is root, so it starts one as that
/// person: a process that is wholly theirs, from its first moment.
struct AtTheScreen;

impl remvanta_engine::FilesWorker for AtTheScreen {
    fn front(&self) -> Front {
        front()
    }

    fn start(&self, person: &str) -> Result<remvanta_engine::Running, String> {
        // Asked once more: between the two somebody else may have come to the screen.
        if front_now(Duration::ZERO) != Front::Person(person.to_owned()) {
            return Err("somebody else has the screen now".into());
        }
        crate::files::room()?;
        let person = account(person.parse().map_err(|_| "no user".to_owned())?)?;
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        crate::files::running(worker_as(&person, &program, crate::files::WORD)?)
    }
}

/// Who has the screen: the number of the user whose own desktop is in front, unlocked. Never root: nobody signs in
/// as root by accident, and a wrong answer here would open everything.
pub fn front() -> Front {
    front_now(Duration::from_secs(2))
}

/// The same, with an answer about the keyboard that is at most this old.
fn front_now(old: Duration) -> Front {
    let Some(session) = session_in_front() else { return Front::Nobody };
    match session.user.filter(|id| *id != 0 && seat::own_desk(Some(&session))) {
        None => Front::Nobody,
        // A lock screen that tells the login service nothing still takes the keyboard. So does an open menu.
        Some(_) if keyboard_was_taken(old) => Front::Unsure,
        Some(id) => Front::Person(id.to_string()),
    }
}

/// Not asked of the screen each time: the question itself takes the keyboard for a moment, which the
/// program that has it can notice. Once it was taken, it is asked each time until it is free again.
fn keyboard_was_taken(old: Duration) -> bool {
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match *last {
        Some((at, false)) if at.elapsed() < old => false,
        _ => {
            let taken = x11::keyboard_taken();
            *last = Some((Instant::now(), taken));
            taken
        }
    }
}

/// For the app of an ordinary user: whether this is the one who runs it.
pub fn is_this_user(person: &str) -> bool {
    // SAFETY: takes nothing and returns a number.
    person == unsafe { libc::getuid() }.to_string()
}

/// Marks every open file but the first three to be closed when the new program starts. Rust opens its files so, but
/// the WebRTC library does not: its sockets would go along to a program of the user. They are marked and not closed,
/// because one of them is what Rust reports a failed start with.
fn close_at_start() {
    const FIRST: libc::c_uint = 3;
    const MARK: libc::c_uint = 4; // CLOSE_RANGE_CLOEXEC
    // SAFETY: plain system calls with numbers, as is allowed between fork and exec.
    unsafe {
        if libc::syscall(libc::SYS_close_range, FIRST, libc::c_uint::MAX, MARK) == 0 {
            return;
        }
        // A kernel from before 5.11.
        let most = libc::sysconf(libc::_SC_OPEN_MAX).clamp(1024, 1 << 20) as libc::c_int;
        for file in FIRST as libc::c_int..most {
            libc::fcntl(file, libc::F_SETFD, libc::FD_CLOEXEC);
        }
    }
}

/// The package unpacks into folders that only root may open. The worker for files is this same program run by an
/// ordinary user, so everybody may read and start it, and only root may change it. Done at each start of
/// the service: an update may have been unpacked by an older version. A link is left alone.
fn for_everyone_to_start(path: &Path) {
    let Ok(about) = std::fs::symlink_metadata(path) else { return };
    if about.file_type().is_symlink() || about.uid() != 0 {
        return;
    }
    let mode = about.mode() & 0o777;
    // Whoever may start it as root may start it at all.
    let wanted = (mode | 0o444 | if about.is_dir() || mode & 0o100 != 0 { 0o111 } else { 0 }) & !0o022;
    if wanted != mode {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(wanted));
    }
    if about.is_dir() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            for_everyone_to_start(&entry.path());
        }
    }
}

struct Account {
    id: u32,
    group: u32,
    groups: Vec<libc::gid_t>,
    name: String,
    home: PathBuf,
}

fn account(id: u32) -> Result<Account, String> {
    use std::os::unix::ffi::OsStringExt;
    // SAFETY: a zeroed passwd is only read after the call filled it; the buffer it points into lives as long.
    let mut user: libc::passwd = unsafe { std::mem::zeroed() };
    let mut text = vec![0; 16 * 1024];
    let mut found = std::ptr::null_mut();
    // SAFETY: every pointer is valid for the length given.
    let failed = unsafe { libc::getpwuid_r(id, &mut user, text.as_mut_ptr(), text.len(), &mut found) };
    if failed != 0 || found.is_null() {
        return Err(format!("there is no user {id}"));
    }
    let mut groups = vec![0 as libc::gid_t; 1024];
    let mut count = groups.len() as libc::c_int;
    // SAFETY: the name comes from the entry above, and `count` is the room there is.
    if unsafe { libc::getgrouplist(user.pw_name, user.pw_gid, groups.as_mut_ptr(), &mut count) } < 0 {
        return Err(format!("the groups of user {id} could not be read"));
    }
    groups.truncate(usize::try_from(count).unwrap_or(0));
    // SAFETY: the pointers in the entry end with a zero and point into `text`.
    let (name, home) = unsafe { (std::ffi::CStr::from_ptr(user.pw_name), std::ffi::CStr::from_ptr(user.pw_dir)) };
    Ok(Account {
        id,
        group: user.pw_gid,
        groups,
        name: name.to_string_lossy().into_owned(),
        home: std::ffi::OsString::from_vec(home.to_bytes().to_vec()).into(),
    })
}

/// Starts a program with the rights of a user and nothing of root's: no group, no variable but what it needs, no
/// open file.
fn worker_as(person: &Account, program: &Path, word: &str) -> Result<Child, String> {
    use std::os::unix::process::CommandExt;
    let mut command = Program::new(program);
    command.arg(word).env_clear().current_dir("/");
    // The package brings its libraries, and says so with these.
    for name in ["LD_LIBRARY_PATH", "PATH", "LANG", "LC_ALL"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command.env("HOME", &person.home).env("USER", &person.name).env("LOGNAME", &person.name);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let (id, group, groups) = (person.id, person.group, person.groups.clone());
    let become_them = move || {
        close_at_start();
        // SAFETY: between fork and exec only these plain system calls are made, with numbers and a list
        // that was made before. Each must work, or nothing is started.
        let became = unsafe {
            libc::setsid() >= 0
                && libc::setgroups(groups.len() as _, groups.as_ptr()) == 0
                && libc::setresgid(group, group, group) == 0
                && libc::setresuid(id, id, id) == 0
                // Looked at once more: there must be no way back to root.
                && libc::geteuid() == id
                && libc::setresuid(0, 0, 0) != 0
                && libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
                && {
                    libc::umask(0o022);
                    true
                }
        };
        if became { Ok(()) } else { Err(std::io::Error::from_raw_os_error(libc::EPERM)) }
    };
    // SAFETY: the closure keeps to what may be done between fork and exec, see above.
    unsafe { command.pre_exec(become_them) };
    command.spawn().map_err(|e| format!("the worker for files did not start: {e}"))
}

/// Where received files go, when the folder is root's own. No folder, no files.
fn received_files() -> Option<PathBuf> {
    if TRIAL.get().is_some() {
        return None;
    }
    let folder = seat::files_dir(DEV);
    match trusted(&folder) {
        Ok(()) => Some(folder),
        Err(why) => {
            remvanta_engine::note(&format!("helper: no files are taken, {why}"));
            None
        }
    }
}

fn config(state_dir: PathBuf) -> Config {
    let os = os_info::get();
    Config {
        state_dir,
        platform: "linux".into(),
        os_version: super::system_name(&format!("{} {}", os.os_type(), os.version())),
        app_version: VERSION.into(),
        computer_name: gethostname::gethostname().to_string_lossy().into_owned(),
        can_host: true,
        input: InputMode::System,
        // The clipboard is the one of the screen the helper is on. A file sent here goes to
        // the folder every user of the PC can read.
        clipboard: ClipboardMode::System,
        files_dir: received_files(),
        files_worker: Some(remvanta_engine::Worker(std::sync::Arc::new(AtTheScreen))),
        test_pattern: false,
        fail_capture: false,
        // Sound belongs to a person's own session; root has none to pass on.
        audio: AudioMode::Off,
        audio_playout: false,
        audio_stats: false,
        update: None::<UpdateConfig>,
        hardware: None,
        trial: TRIAL.get().is_some(),
    }
}

fn helper() -> i32 {
    if let Some(trial) = TRIAL.get() {
        if crate::hooks::trial("break").as_deref() == Some("helper") {
            return 1;
        }
        trial::stay_marked(trial);
    }
    let folder = state_dir();
    // The clipboard is the signed-in person's. At the lock and sign-in screens it stays shut:
    // whoever connects then has not shown that they are that person.
    remvanta_engine::set_clipboard_gate(own_desk);
    let places = host::Places { folder: folder.clone(), busy: busy_note(), status: status_file(), version: VERSION };
    let desk = Desk { strip: x11::Strip::start(), service: std::os::unix::process::parent_id() };
    host::run(config(folder), places, &desk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_may_start_the_program_and_only_root_may_change_it() {
        if !is_root() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("remvanta-program-{}", std::process::id()));
        let sub = dir.join("usr");
        std::fs::create_dir_all(&sub).unwrap();
        let made = |name: &str, mode: u32| {
            std::fs::write(sub.join(name), "x").unwrap();
            std::fs::set_permissions(sub.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
        };
        made("program", 0o700);
        made("data", 0o622);
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::os::unix::fs::symlink("/etc/shadow", sub.join("link")).unwrap();
        let shadow = std::fs::metadata("/etc/shadow").unwrap().mode();
        for_everyone_to_start(&dir);
        let mode = |path: PathBuf| std::fs::metadata(path).unwrap().mode() & 0o777;
        assert_eq!((mode(sub.clone()), mode(sub.join("program")), mode(sub.join("data"))), (0o755, 0o755, 0o644));
        assert_eq!(std::fs::metadata("/etc/shadow").unwrap().mode(), shadow, "a link leads nowhere");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Runs only as root, as the tests in the container do. The worker is this test's own program started with
    /// another word, which does nothing: what counts here is who it is.
    #[test]
    fn a_worker_is_wholly_the_person_and_has_nothing_of_roots() {
        if !is_root() {
            return;
        }
        // "daemon": every Debian has it.
        let person = account(1).unwrap();
        assert_eq!((person.name.as_str(), person.id, person.groups.as_slice()), ("daemon", 1, &[1][..]));
        assert!(account(4_000_000_000).is_err());
        // A file that is not opened the careful way, as the WebRTC library opens its sockets.
        // SAFETY: the name ends with a zero.
        let open = unsafe { libc::open(c"/etc/shadow".as_ptr(), libc::O_RDONLY) };
        assert!(open > 2);
        let mut child = worker_as(&person, Path::new("/bin/sleep"), "20").unwrap();
        // It has started once its name is the new program's.
        let about = |what: &str| std::fs::read_to_string(format!("/proc/{}/{what}", child.id())).unwrap();
        while about("comm").trim() != "sleep" {
            std::thread::sleep(Duration::from_millis(5));
        }
        let status = about("status");
        // Its own start opens its libraries for a moment. What it was given stays open.
        let files = || {
            let list = std::fs::read_dir(format!("/proc/{}/fd", child.id())).unwrap();
            let mut files: Vec<_> = list.map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            files.sort();
            files
        };
        let (started, mut now) = (Instant::now(), files());
        while now.len() > 3 && started.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
            now = files();
        }
        let files = now;
        // SAFETY: opened above.
        unsafe { libc::close(open) };
        assert_eq!(files, ["0", "1", "2"], "a file of root's went along");
        let _ = child.kill();
        let _ = child.wait();
        for line in ["Uid:\t1\t1\t1\t1", "Gid:\t1\t1\t1\t1", "CapEff:\t0000000000000000", "CapPrm:\t0000000000000000", "NoNewPrivs:\t1"] {
            assert!(status.contains(line), "{line} in {status}");
        }
        let groups = status.lines().find(|line| line.starts_with("Groups:")).unwrap();
        assert_eq!(groups.split_whitespace().skip(1).collect::<Vec<_>>(), ["1"], "root's groups are gone");
        assert!(is_root(), "this program is still root");
    }
}
