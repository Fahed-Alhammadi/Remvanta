//! The Linux side of the system service, as far as it can be decided without a Linux
//! computer: which screen is the one in front, who is signed in at it, where the service
//! keeps its things. `linux.rs` carries these decisions out. Tested on every system.
//!
//! Only X11 can be shared this way. A Wayland screen gives its picture to a program only
//! after a person at the computer said yes, which nobody can do at a sign-in screen.

// Only Linux has this service; the decisions are still tested on every system.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::path::{Path, PathBuf};

/// One X server that runs on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XServer {
    pub pid: u32,
    /// The number after the colon in `DISPLAY`, when the command line names it.
    pub display: Option<u32>,
    /// The file with the secret a program needs to draw on it.
    pub auth: Option<PathBuf>,
    /// The virtual terminal it shows on, when the command line names it.
    pub vt: Option<u32>,
}

/// Reads an X server from a process's short name and arguments. None for any other
/// program, for a server inside another one (Xwayland, Xephyr, Xnest), one with no screen
/// (Xvfb, Xvnc), and one for a second seat: none of them is this computer's own screen.
pub fn x_server(pid: u32, name: &str, arguments: &[String]) -> Option<XServer> {
    if !matches!(name, "Xorg" | "X" | "Xorg.bin") {
        return None;
    }
    let mut server = XServer { pid, display: None, auth: None, vt: None };
    let mut rest = arguments.iter().skip(1);
    while let Some(argument) = rest.next() {
        match argument.as_str() {
            "-auth" => server.auth = rest.next().map(PathBuf::from),
            "-seat" => {
                if rest.next().is_some_and(|seat| seat != "seat0") {
                    return None;
                }
            }
            other => {
                if let Some(number) = other.strip_prefix(':') {
                    server.display = server.display.or(number.parse().ok());
                } else if let Some(number) = other.strip_prefix("vt") {
                    server.vt = server.vt.or(number.parse().ok());
                }
            }
        }
    }
    Some(server)
}

/// What the system itself says about a process that looks like an X server. Its command
/// line says anything its starter liked; these cannot be made up by a person without rights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// The user who started the process: its real user, also when it has become root.
    pub owner: u32,
    /// The name of the program file that really runs, whatever it was started as.
    pub program: String,
    /// Its program file is root's own and nobody else can write it.
    pub program_trusted: bool,
    /// The virtual terminal it holds open, or has as its own.
    pub terminal: Option<u32>,
    /// The display it listens on itself.
    pub display: Option<u32>,
    /// The secret file it names is root's or its own user's, and a plain file.
    pub auth_trusted: bool,
}

/// Decides whether a process that calls itself an X server is taken for one, and on which
/// terminal and display it really is. Any user can start a program named like an X server,
/// and the helper types into the screen it is given: passwords among other things.
/// - The file that runs must be the system's own X server: a link named Xorg to another
///   system program (one that becomes root and waits, like sudo) is none.
/// - The terminal is the one the system says it holds, never the one it claims.
/// - The display is the one it listens on itself. One that names another's is refused.
/// - The secret file must be root's or the server's own user's: root does not read
///   somebody else's secret and hand it to this server.
/// - A server on no terminal at all (a computer with no screen of its own) must be root's.
pub fn settle(server: XServer, facts: &Facts) -> Option<XServer> {
    if !matches!(facts.program.as_str(), "Xorg" | "X" | "Xorg.bin") || !facts.program_trusted || !facts.auth_trusted {
        return None;
    }
    if facts.terminal.is_none() && facts.owner != 0 {
        return None;
    }
    let display = facts.display?;
    if server.display.is_some_and(|claimed| claimed != display) {
        return None;
    }
    Some(XServer { vt: facts.terminal, display: Some(display), ..server })
}

/// Whether the secret file an X server names may be read for it. `file` is what the system
/// says about the path itself (not what a link there points to): whether it is a plain
/// file, and whose. None when the server names no file.
pub fn auth_trusted(file: Option<(bool, u32)>, server_user: u32) -> bool {
    match file {
        None => true,
        Some((plain, owner)) => plain && (owner == 0 || owner == server_user),
    }
}

/// The real user of a process, from the text of `/proc/<pid>/status`.
pub fn real_user(status: &str) -> Option<u32> {
    status.lines().find_map(|line| line.strip_prefix("Uid:"))?.split_whitespace().next()?.parse().ok()
}

/// The virtual terminal among the files a process holds open ("/dev/tty7").
pub fn vt_of_links(links: &[String]) -> Option<u32> {
    links.iter().find_map(|link| {
        let number = link.strip_prefix("/dev/tty")?;
        let terminal: u32 = number.parse().ok().filter(|_| number.bytes().all(|b| b.is_ascii_digit()))?;
        (1..=63).contains(&terminal).then_some(terminal)
    })
}

/// The terminal number in a line of `/proc/<pid>/stat`, when the process's terminal is a
/// virtual one. For an X server whose command line does not name its terminal.
pub fn vt_of_stat(stat: &str) -> Option<u32> {
    // The name is in brackets and may hold anything: count from the last one.
    let after = &stat[stat.rfind(')')? + 1..];
    let terminal: u64 = after.split_whitespace().nth(4)?.parse().ok()?;
    let (major, minor) = ((terminal >> 8) & 0xfff, (terminal & 0xff) | ((terminal >> 12) & 0xfff00));
    (major == 4 && (1..=63).contains(&minor)).then_some(minor as u32)
}

/// The display number of the X server that owns one of the sockets `inodes`, from the text
/// of `/proc/net/unix`. For a server that was told its number through `-displayfd`.
pub fn display_of_sockets(net_unix: &str, inodes: &[u64]) -> Option<u32> {
    net_unix.lines().find_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (inode, path) = (fields.get(6)?.parse::<u64>().ok()?, fields.get(7)?);
        if !inodes.contains(&inode) {
            return None;
        }
        path.trim_start_matches('@').strip_prefix("/tmp/.X11-unix/X")?.parse().ok()
    })
}

/// The terminal in front, from `/sys/class/tty/tty0/active` ("tty7").
pub fn active_vt(text: &str) -> Option<u32> {
    let number = text.trim().strip_prefix("tty")?;
    number.parse().ok().filter(|_| number.bytes().all(|b| b.is_ascii_digit()))
}

/// The screen a helper draws on and reads from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// As in `DISPLAY`: ":0".
    pub display: String,
    pub auth: Option<PathBuf>,
}

/// The screen in front: the X server on the terminal in front. A computer with no
/// terminals to switch (a container, some servers) has one X server at most, and that one
/// is taken. None when what is in front is not an X server: a text terminal, or Wayland.
pub fn on_screen(active: Option<u32>, servers: &[XServer]) -> Option<Screen> {
    let screen = |server: &XServer| Some(Screen { display: format!(":{}", server.display?), auth: server.auth.clone() });
    if let Some(server) = active.and_then(|vt| servers.iter().find(|server| server.vt == Some(vt))) {
        return screen(server);
    }
    let mut without = servers.iter().filter(|server| server.vt.is_none());
    match (without.next(), without.next()) {
        (Some(only), None) => screen(only),
        _ => None,
    }
}

/// What the service does about its helper.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Nothing,
    Start,
    /// The helper serves a screen that is no longer in front: stop it.
    Stop,
}

/// Decides from the screen in front and the screen of the helper that runs, if one does.
/// Called again after every step, so one thing at a time is enough.
pub fn change<T: PartialEq>(on_screen: Option<&T>, helper: Option<&T>) -> Change {
    match (on_screen, helper) {
        (Some(front), Some(served)) if front == served => Change::Nothing,
        (_, Some(_)) => Change::Stop,
        (Some(_), None) => Change::Start,
        (None, None) => Change::Nothing,
    }
}

/// What the system's login service says about the session in front.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Session {
    /// "user" for a person's own session, "greeter" for the sign-in screen.
    pub class: String,
    pub locked: bool,
    /// The person's number on this system.
    pub user: Option<u32>,
}

/// The id of the session in front, from `loginctl show-seat seat0 -p ActiveSession`.
pub fn active_session(text: &str) -> Option<String> {
    let id = text.lines().find_map(|line| line.strip_prefix("ActiveSession="))?.trim();
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then(|| id.to_string())
}

/// Reads `loginctl show-session <id> -p Class -p LockedHint -p User`.
pub fn session(text: &str) -> Session {
    let value = |key: &str| text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('=')).unwrap_or_default().trim();
    Session { class: value("Class").to_string(), locked: value("LockedHint") == "yes", user: value("User").parse().ok() }
}

/// Whether a signed-in person's own desktop is in front, unlocked. Only there a person can
/// be asked, and only there the clipboard is passed: at the sign-in screen and the lock
/// screen whoever is there has not shown who they are. Not known means no.
pub fn own_desk(session: Option<&Session>) -> bool {
    session.is_some_and(|session| session.class == "user" && !session.locked)
}

/// The name systemd knows the service by. A development build is a service of its own.
pub fn unit_name(dev: bool) -> &'static str {
    if dev { "remvanta-dev.service" } else { "remvanta.service" }
}

/// The computer's own identity. Only root may open it.
pub fn state_dir(dev: bool) -> PathBuf {
    PathBuf::from(if dev { "/var/lib/remvanta-dev" } else { "/var/lib/remvanta" })
}

/// What the service says about itself, for the app of any user to read. Gone at a restart.
pub fn status_dir(dev: bool) -> PathBuf {
    PathBuf::from(if dev { "/run/remvanta-dev" } else { "/run/remvanta" })
}

/// Where a file sent to this PC through the service is put: one folder every user of the
/// PC may read and only root may write. The service is nobody's own account.
pub fn files_dir(dev: bool) -> PathBuf {
    PathBuf::from(if dev { "/srv/remvanta-dev" } else { "/srv/remvanta" })
}

/// Where the service's copy of the program lives: a folder only root can write. The app's
/// own file is its user's, and a program root runs must never come from there.
pub fn program_dir(dev: bool) -> PathBuf {
    PathBuf::from(if dev { "/opt/remvanta-dev-service" } else { "/opt/remvanta-service" })
}

/// What systemd starts, inside the program's folder: the packaged app's own starter when
/// the program came out of a package, which brings the libraries it needs; else the
/// program itself.
pub fn program(folder: &Path, packaged: bool) -> PathBuf {
    if packaged { folder.join("AppRun") } else { folder.join("usr/bin/remvanta") }
}

/// The unit file: started with the computer, started again when it ends.
pub fn unit(program: &Path) -> String {
    // The path is one of this file's own; still nothing in it may end the line or the quotes.
    let path: String = program.to_string_lossy().chars().filter(|c| !c.is_control() && !matches!(c, '"' | '\\' | '%' | '$')).collect();
    format!(
        "[Unit]\n\
         Description=Remvanta: reach this PC before anyone has signed in and while it is locked\n\
         After=network-online.target display-manager.service\n\
         Wants=network-online.target\n\
         \n\
         [Service]\n\
         ExecStart=\"{path}\" service\n\
         Restart=always\n\
         RestartSec=5\n\
         NoNewPrivileges=yes\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n"
    )
}

/// Whether the service can be set up here at all: asked before anything is changed, so that
/// a PC it cannot run on keeps nothing half done. `tools`: the system's programs it needs
/// and did not find.
pub fn can_be_set_up(systemd: bool, tools: &[&str]) -> Result<(), String> {
    if !systemd {
        return Err("The Remvanta service cannot run on this PC: it is started by systemd, and this PC does not run systemd. \
                    Nothing was changed. The app itself works without the service."
            .into());
    }
    if !tools.is_empty() {
        return Err(format!("The Remvanta service needs programs this PC does not have: {}. Nothing was changed.", tools.join(", ")));
    }
    Ok(())
}

/// Said after setting up a PC that has nothing the service could show.
pub fn no_screen_note(x_server: bool, apt: bool) -> Option<String> {
    let how = if apt { " For example: sudo apt install lightdm xfce4" } else { "" };
    (!x_server).then(|| {
        format!("Nobody can connect yet: the service shares an X11 screen, and this PC has no X server (Xorg). Install a desktop that uses X11.{how}")
    })
}

/// Whether a folder may be trusted with the computer's identity or with what root writes:
/// a real folder, root's own, that nobody else can write.
pub fn folder_trusted(is_dir: bool, is_link: bool, owner: u32, mode: u32) -> Result<(), &'static str> {
    if is_link || !is_dir {
        return Err("it is not a folder of its own");
    }
    if owner != 0 {
        return Err("it does not belong to root");
    }
    if mode & 0o022 != 0 {
        return Err("others can write to it");
    }
    Ok(())
}

/// The user a process acts as, from the text of `/proc/self/status`.
pub fn acting_user(status: &str) -> Option<u32> {
    status.lines().find_map(|line| line.strip_prefix("Uid:"))?.split_whitespace().nth(1)?.parse().ok()
}

/// Text for the one font every X server has, which knows Western European letters only:
/// anything else becomes a question mark.
pub fn plain_letters(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| match c {
            c if c.is_whitespace() => b' ',
            ' '..='~' | '\u{a0}'..='\u{ff}' => c as u8,
            _ => b'?',
        })
        .collect()
}

/// Breaks text into lines of at most `width` letters, at spaces, keeping its own line breaks.
pub fn lines(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split(' ').filter(|word| !word.is_empty()) {
            let mut word: Vec<char> = word.chars().collect();
            while word.len() > width.max(1) {
                if !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                }
                out.push(word.drain(..width.max(1)).collect());
            }
            let word: String = word.into_iter().collect();
            if line.is_empty() {
                line = word;
            } else if line.chars().count() + 1 + word.chars().count() <= width {
                line.push(' ');
                line.push_str(&word);
            } else {
                out.push(std::mem::replace(&mut line, word));
            }
        }
        out.push(line);
    }
    out
}

/// Written into the program, so the version of a program file can be read without running
/// it: the signature of an update covers the file, not the number its feed gives.
pub const VERSION_MARK: &str = concat!("\u{1}remvanta-version=", env!("REMVANTA_VERSION_SAID"), ";");

/// How much of the mark comes before the version.
const MARK_START: usize = "\u{1}remvanta-version=".len();
/// Keeps the mark in the program file even where nothing reads it.
#[used]
static KEPT: &str = VERSION_MARK;

/// The version a program file says it is.
pub fn version_in(program: &[u8]) -> Option<String> {
    let start = &VERSION_MARK.as_bytes()[..MARK_START];
    program.windows(start.len()).enumerate().filter(|(_, window)| *window == start).find_map(|(at, _)| {
        let rest = &program[at + start.len()..];
        let version = &rest[..rest.iter().take(32).position(|b| *b == b';')?];
        let fits = !version.is_empty() && version.iter().all(|b| b.is_ascii_digit() || *b == b'.');
        fits.then(|| String::from_utf8_lossy(version).into_owned())
    })
}

/// Whether the words a process was started with are the service's: the program, and `service`.
pub fn is_service(line: &[u8]) -> bool {
    line.split(|byte| *byte == 0).nth(1) == Some(b"service")
}

/// Why the app cannot offer the service here, or empty. A Wayland screen could not be shared by it,
/// and without `pkexec` nobody can be asked for an administrator.
pub fn lacks(systemd: bool, wayland: bool, pkexec: bool) -> &'static str {
    match (systemd, wayland, pkexec) {
        (false, ..) => "no_systemd",
        (_, true, _) => "wayland",
        (.., false) => "no_pkexec",
        _ => "",
    }
}

/// What `pkexec` says with its own exit code when it did not start the program. Only believed when
/// the program itself said nothing: it could end with the same number.
pub fn refusal(code: Option<i32>) -> Option<&'static str> {
    match code {
        Some(126) => Some("The question for an administrator was closed. Nothing was changed."),
        Some(127) => Some("The system got no administrator's yes. Nothing was changed."),
        _ => None,
    }
}

/// What the app starts to run one of the administrator's commands: the system's own
/// question for an administrator (`pkexec`), then the program and the command's words.
pub fn as_administrator(program: &Path, words: &str) -> Vec<String> {
    let mut command = vec!["pkexec".to_string(), program.to_string_lossy().into_owned()];
    command.extend(words.split_whitespace().map(str::to_string));
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn a_refused_question_is_told_from_a_program_that_failed() {
        assert!(refusal(Some(126)).is_some_and(|why| why.contains("closed")));
        assert!(refusal(Some(127)).is_some());
        assert_ne!(refusal(Some(126)), refusal(Some(127)));
        for other in [None, Some(0), Some(1), Some(101)] {
            assert_eq!(refusal(other), None, "{other:?}");
        }
    }

    #[test]
    fn the_service_is_known_by_its_word() {
        assert!(is_service(b"/opt/remvanta-service/usr/bin/remvanta\0service\0"));
        for other in [&b"/opt/remvanta-service/usr/bin/remvanta\0helper\0"[..], b"/usr/bin/service\0", b"sh\0-c\0service\0", b""] {
            assert!(!is_service(other));
        }
    }

    #[test]
    fn the_app_says_why_it_cannot_offer_the_service() {
        assert_eq!(lacks(true, false, true), "");
        assert_eq!(lacks(false, true, false), "no_systemd");
        assert_eq!(lacks(true, true, false), "wayland", "installing pkexec would not help");
        assert_eq!(lacks(true, false, false), "no_pkexec");
    }

    #[test]
    fn an_x_server_is_read_from_how_each_display_manager_starts_it() {
        // LightDM.
        let lightdm = words("/usr/lib/xorg/Xorg -core :0 -seat seat0 -auth /var/run/lightdm/root/:0 -nolisten tcp vt7 -novtswitch");
        assert_eq!(
            x_server(812, "Xorg", &lightdm),
            Some(XServer { pid: 812, display: Some(0), auth: Some("/var/run/lightdm/root/:0".into()), vt: Some(7) })
        );
        // GDM: the number comes through -displayfd, so the command line does not have it.
        let gdm = words("/usr/lib/xorg/Xorg vt1 -displayfd 3 -auth /run/user/120/gdm/Xauthority -nolisten tcp -background none -noreset");
        assert_eq!(
            x_server(1500, "Xorg", &gdm),
            Some(XServer { pid: 1500, display: None, auth: Some("/run/user/120/gdm/Xauthority".into()), vt: Some(1) })
        );
        // SDDM, and a server somebody started by hand.
        let sddm =
            words("/usr/lib/xorg/Xorg -nolisten tcp -background none -seat seat0 vt2 -auth /run/sddm/xauth_AbC -noreset -displayfd 16");
        assert_eq!(x_server(7, "Xorg", &sddm).and_then(|server| server.vt), Some(2));
        assert_eq!(x_server(9, "X", &words("X :7 -noreset")), Some(XServer { pid: 9, display: Some(7), auth: None, vt: None }));
    }

    #[test]
    fn what_is_not_this_computers_own_screen_is_no_x_server() {
        assert_eq!(x_server(1, "Xwayland", &words("Xwayland :0 -rootless -auth /run/user/1000/.mutter-Xwaylandauth")), None);
        assert_eq!(x_server(1, "Xvfb", &words("Xvfb :99")), None);
        assert_eq!(x_server(1, "Xephyr", &words("Xephyr :2")), None);
        assert_eq!(x_server(1, "Xvnc", &words("Xvnc :1")), None);
        assert_eq!(x_server(1, "bash", &words("bash -c Xorg")), None);
        // A second seat is another person's screen and keyboard, not the PC's own.
        assert_eq!(x_server(1, "Xorg", &words("Xorg :1 -seat seat1 -auth /a vt8")), None);
        // An option without its value, and a number that is none.
        assert_eq!(x_server(1, "Xorg", &words("Xorg :x -auth")), Some(XServer { pid: 1, display: None, auth: None, vt: None }));
    }

    #[test]
    fn a_process_is_an_x_server_only_by_what_the_system_says_about_it() {
        let claimed = XServer { pid: 5, display: Some(0), auth: Some("/a".into()), vt: Some(1) };
        let facts = |owner, program_trusted, terminal| Facts {
            owner,
            program: "Xorg".into(),
            program_trusted,
            terminal,
            display: Some(0),
            auth_trusted: true,
        };
        // The greeter's server as root, and a person's own as themselves: both hold their terminal.
        assert_eq!(settle(claimed.clone(), &facts(0, true, Some(1))), Some(claimed.clone()));
        assert_eq!(settle(claimed.clone(), &facts(1000, true, Some(1))), Some(claimed.clone()));
        // It says terminal 1 and holds terminal 3: the system's word counts.
        assert_eq!(settle(claimed.clone(), &facts(1000, true, Some(3))).and_then(|server| server.vt), Some(3));
        // A program of somebody's own making, named like an X server.
        assert_eq!(settle(claimed.clone(), &facts(1000, false, Some(1))), None);
        assert_eq!(settle(claimed.clone(), &facts(0, false, Some(1))), None);
        // It says terminal 1 and holds none: a person signed in from far can do that.
        assert_eq!(settle(claimed.clone(), &facts(1000, true, None)), None);
        // On a computer with no terminals, root's own server is the screen.
        assert_eq!(settle(claimed.clone(), &facts(0, true, None)), Some(XServer { vt: None, ..claimed }));
    }

    #[test]
    fn a_system_program_under_an_x_servers_name_is_not_one() {
        let claimed = XServer { pid: 5, display: Some(9), auth: None, vt: None };
        let real = Facts { owner: 0, program: "Xorg".into(), program_trusted: true, terminal: None, display: Some(9), auth_trusted: true };
        assert_eq!(settle(claimed.clone(), &real), Some(claimed.clone()));
        // A link named Xorg to a program that becomes root (sudo, su) and waits: the file
        // that really runs has another name.
        for other in ["sudo", "su", "Xvfb", "Xvnc", "tail", ""] {
            assert_eq!(settle(claimed.clone(), &Facts { program: other.into(), ..real.clone() }), None, "{other}");
        }
        for name in ["Xorg", "X", "Xorg.bin"] {
            assert!(settle(claimed.clone(), &Facts { program: name.into(), ..real.clone() }).is_some(), "{name}");
        }
    }

    #[test]
    fn the_display_is_the_one_the_process_itself_listens_on() {
        let real =
            Facts { owner: 0, program: "Xorg".into(), program_trusted: true, terminal: Some(7), display: Some(0), auth_trusted: true };
        let claims = |display| XServer { pid: 5, display, auth: None, vt: Some(7) };
        // Told its number another way (-displayfd): the socket says it.
        assert_eq!(settle(claims(None), &real).and_then(|server| server.display), Some(0));
        // It says :9, where somebody else's server listens, and holds :0 or nothing.
        assert_eq!(settle(claims(Some(9)), &real), None);
        assert_eq!(settle(claims(Some(0)), &Facts { display: None, ..real.clone() }), None);
        assert_eq!(settle(claims(None), &Facts { display: None, ..real.clone() }), None);
    }

    #[test]
    fn a_secret_file_that_is_not_the_servers_own_is_not_used() {
        let claimed = XServer { pid: 5, display: Some(0), auth: Some("/home/other/.Xauthority".into()), vt: Some(7) };
        let real =
            Facts { owner: 1000, program: "Xorg".into(), program_trusted: true, terminal: Some(7), display: Some(0), auth_trusted: true };
        assert!(settle(claimed.clone(), &real).is_some());
        assert_eq!(settle(claimed, &Facts { auth_trusted: false, ..real }), None);
        // Root's own file, the server's own file, and no file at all; not another person's,
        // not a link, a pipe or a folder.
        assert!(auth_trusted(None, 1000));
        assert!(auth_trusted(Some((true, 0)), 1000));
        assert!(auth_trusted(Some((true, 1000)), 1000));
        assert!(!auth_trusted(Some((true, 1001)), 1000));
        assert!(!auth_trusted(Some((false, 1000)), 1000));
        assert!(!auth_trusted(Some((false, 0)), 0));
    }

    #[test]
    fn the_user_a_process_really_is_comes_from_its_status() {
        // A program that becomes root keeps the person who started it as its real user.
        assert_eq!(real_user("Name:\tsudo\nUid:\t1000\t0\t0\t0\nGid:\t1000\t0\t0\t0\n"), Some(1000));
        assert_eq!(real_user("Name:\tXorg\nUid:\t0\t0\t0\t0\n"), Some(0));
        assert_eq!(real_user("Name:\tXorg\n"), None);
        assert_eq!(real_user("Uid:\tx\n"), None);
    }

    #[test]
    fn the_terminal_a_process_holds_is_found_among_its_open_files() {
        let links = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(vt_of_links(&links(&["/dev/null", "socket:[812]", "/dev/tty7", "/dev/dri/card0"])), Some(7));
        assert_eq!(vt_of_links(&links(&["/dev/tty", "/dev/tty0", "/dev/ttyS0", "/dev/pts/3", "/dev/tty64", "/dev/tty7 (deleted)"])), None);
        assert_eq!(vt_of_links(&[]), None);
    }

    #[test]
    fn the_terminal_of_a_process_is_read_from_its_stat_line() {
        // Field 7 is the terminal: major 4 is a virtual terminal, the minor its number.
        assert_eq!(vt_of_stat("1500 (Xorg) S 1400 1500 1500 1026 1500 4194560 1 0"), Some(2));
        // A name with spaces and brackets does not shift the fields.
        assert_eq!(vt_of_stat("1500 (X (or) g) S 1400 1500 1500 1031 1500 4194560"), Some(7));
        // A pseudo terminal (major 136), no terminal, and a broken line.
        assert_eq!(vt_of_stat("1500 (Xorg) S 1400 1500 1500 34816 1500 4194560"), None);
        assert_eq!(vt_of_stat("1500 (Xorg) S 1400 1500 1500 0 1500 4194560"), None);
        assert_eq!(vt_of_stat("nothing"), None);
    }

    #[test]
    fn the_display_number_is_found_through_the_servers_sockets() {
        let net = "Num       RefCount Protocol Flags    Type St Inode Path\n\
                   0000000000000000: 00000002 00000000 00010000 0001 01 20111 @/tmp/.X11-unix/X1\n\
                   0000000000000000: 00000002 00000000 00010000 0001 01 20112 /tmp/.X11-unix/X1\n\
                   0000000000000000: 00000002 00000000 00010000 0001 01 30001 /tmp/.X11-unix/X0\n\
                   0000000000000000: 00000003 00000000 00000000 0001 03 20200 /run/dbus/system_bus_socket\n\
                   0000000000000000: 00000003 00000000 00000000 0001 03 20300\n";
        assert_eq!(display_of_sockets(net, &[5, 20112]), Some(1));
        assert_eq!(display_of_sockets(net, &[20111]), Some(1));
        assert_eq!(display_of_sockets(net, &[30001]), Some(0));
        assert_eq!(display_of_sockets(net, &[20200, 20300]), None);
        assert_eq!(display_of_sockets("", &[1]), None);
    }

    #[test]
    fn the_terminal_in_front_is_read() {
        assert_eq!(active_vt("tty7\n"), Some(7));
        assert_eq!(active_vt("tty1"), Some(1));
        assert_eq!(active_vt("ttyS0\n"), None);
        assert_eq!(active_vt(""), None);
    }

    fn server(pid: u32, display: u32, vt: Option<u32>) -> XServer {
        XServer { pid, display: Some(display), auth: Some(format!("/auth/{display}").into()), vt }
    }

    #[test]
    fn the_screen_in_front_is_the_x_server_on_the_terminal_in_front() {
        let greeter = server(1, 0, Some(1));
        let person = server(2, 1, Some(2));
        let both = [greeter.clone(), person.clone()];
        assert_eq!(on_screen(Some(1), &both), Some(Screen { display: ":0".into(), auth: Some("/auth/0".into()) }));
        assert_eq!(on_screen(Some(2), &both), Some(Screen { display: ":1".into(), auth: Some("/auth/1".into()) }));
        // A text terminal, or a Wayland session, is in front: nothing to share.
        assert_eq!(on_screen(Some(3), &both), None);
        // Which terminal is in front is not known, and two servers could be it.
        assert_eq!(on_screen(None, &both), None);
    }

    #[test]
    fn a_computer_without_terminals_has_its_one_x_server_in_front() {
        let only = server(1, 7, None);
        assert_eq!(on_screen(None, std::slice::from_ref(&only)), Some(Screen { display: ":7".into(), auth: Some("/auth/7".into()) }));
        // The terminal in front belongs to something else (the host of a container).
        assert_eq!(on_screen(Some(1), std::slice::from_ref(&only)), Some(Screen { display: ":7".into(), auth: Some("/auth/7".into()) }));
        // Two such servers: not known which one a person looks at.
        assert_eq!(on_screen(None, &[only.clone(), server(2, 8, None)]), None);
        // A server whose number is not known cannot be drawn on.
        assert_eq!(on_screen(Some(1), &[XServer { pid: 1, display: None, auth: None, vt: Some(1) }]), None);
        assert_eq!(on_screen(Some(1), &[]), None);
    }

    #[test]
    fn the_helper_follows_the_screen_in_front_one_step_at_a_time() {
        let (a, b) = (":0".to_string(), ":1".to_string());
        assert_eq!(change(Some(&a), None), Change::Start);
        assert_eq!(change(Some(&a), Some(&a)), Change::Nothing);
        assert_eq!(change(Some(&b), Some(&a)), Change::Stop);
        assert_eq!(change(None, Some(&a)), Change::Stop);
        assert_eq!(change::<String>(None, None), Change::Nothing);
    }

    #[test]
    fn the_session_in_front_is_read_from_the_login_service() {
        assert_eq!(active_session("ActiveSession=c2\n"), Some("c2".into()));
        assert_eq!(active_session("ActiveSession=\n"), None);
        assert_eq!(active_session("ActiveSession=3; rm -rf /\n"), None);
        assert_eq!(active_session(""), None);
        assert_eq!(session("Class=user\nLockedHint=no\n"), Session { class: "user".into(), locked: false, user: None });
        assert_eq!(session("Class=user\nLockedHint=no\nUser=1000\n").user, Some(1000));
        assert_eq!(session("Class=user\nLockedHint=no\nUser=me\n").user, None);
        assert_eq!(session("LockedHint=yes\nClass=user\n"), Session { class: "user".into(), locked: true, user: None });
        assert_eq!(session("Class=greeter\nLockedHint=no\n"), Session { class: "greeter".into(), locked: false, user: None });
        assert_eq!(session(""), Session::default());
    }

    #[test]
    fn only_a_persons_own_unlocked_desktop_is_one_where_they_can_be_asked() {
        let at = |class: &str, locked| Session { class: class.into(), locked, user: None };
        assert!(own_desk(Some(&at("user", false))));
        assert!(!own_desk(Some(&at("user", true))));
        assert!(!own_desk(Some(&at("greeter", false))));
        assert!(!own_desk(Some(&at("", false))));
        // Not known is no.
        assert!(!own_desk(None));
    }

    #[test]
    fn a_development_build_is_a_service_of_its_own_with_its_own_folders() {
        assert_eq!(unit_name(false), "remvanta.service");
        assert_eq!(state_dir(false), Path::new("/var/lib/remvanta"));
        assert_eq!(status_dir(false), Path::new("/run/remvanta"));
        assert_eq!(files_dir(false), Path::new("/srv/remvanta"));
        assert_eq!(program_dir(false), Path::new("/opt/remvanta-service"));
        assert_ne!(unit_name(true), unit_name(false));
        for folder in [state_dir, status_dir, files_dir, program_dir] {
            assert_ne!(folder(true), folder(false));
            assert!(folder(true).to_string_lossy().contains("remvanta-dev"));
        }
    }

    // Paths of a Linux PC: on Windows the same joins are written with backslashes.
    #[cfg(unix)]
    #[test]
    fn systemd_starts_the_packaged_apps_own_starter_and_starts_it_again() {
        let folder = program_dir(false);
        assert_eq!(program(&folder, true), Path::new("/opt/remvanta-service/AppRun"));
        assert_eq!(program(&folder, false), Path::new("/opt/remvanta-service/usr/bin/remvanta"));
        let text = unit(&program(&folder, true));
        assert!(text.contains("\nExecStart=\"/opt/remvanta-service/AppRun\" service\n"), "{text}");
        assert!(text.contains("\nRestart=always\n"), "{text}");
        assert!(text.contains("\nWantedBy=multi-user.target\n"), "{text}");
        // Every line is a section, a setting or empty: nothing a path could smuggle in.
        assert!(unit(Path::new("/opt/a\nUser=x")).lines().all(|line| line != "User=x"));
    }

    #[test]
    fn what_a_pc_lacks_is_said_in_one_message() {
        assert_eq!(can_be_set_up(true, &[]), Ok(()));
        let no_systemd = can_be_set_up(false, &["systemctl"]).unwrap_err();
        assert!(no_systemd.contains("does not run systemd") && no_systemd.contains("Nothing was changed"), "{no_systemd}");
        let tools = can_be_set_up(true, &["loginctl", "chmod"]).unwrap_err();
        assert!(tools.contains("loginctl, chmod"), "{tools}");
        assert_eq!(no_screen_note(true, true), None);
        assert!(no_screen_note(false, true).unwrap().contains("sudo apt install"));
        assert!(!no_screen_note(false, false).unwrap().contains("apt"));
    }

    #[test]
    fn only_roots_own_folder_that_nobody_else_can_write_is_trusted() {
        assert_eq!(folder_trusted(true, false, 0, 0o700), Ok(()));
        assert_eq!(folder_trusted(true, false, 0, 0o755), Ok(()));
        assert!(folder_trusted(true, false, 1000, 0o700).is_err());
        assert!(folder_trusted(true, false, 0, 0o775).is_err());
        assert!(folder_trusted(true, false, 0, 0o757).is_err());
        assert!(folder_trusted(true, true, 0, 0o700).is_err());
        assert!(folder_trusted(false, false, 0, 0o700).is_err());
    }

    #[test]
    fn the_acting_user_is_read_from_the_process_status() {
        // Real, effective, saved, file system: the second one counts.
        assert_eq!(acting_user("Name:\tremvanta\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\n"), Some(0));
        assert_eq!(acting_user("Name:\tremvanta\nUid:\t1000\t1000\t1000\t1000\n"), Some(1000));
        assert_eq!(acting_user("Name:\tremvanta\n"), None);
    }

    #[test]
    fn text_for_the_screen_keeps_to_the_letters_the_font_has() {
        assert_eq!(plain_letters("Café 1"), vec![b'C', b'a', b'f', 0xE9, b' ', b'1']);
        assert_eq!(plain_letters("فهد A"), b"??? A".to_vec());
        assert_eq!(plain_letters("a\tb\u{7f}"), b"a b?".to_vec());
    }

    #[test]
    fn long_text_is_broken_at_spaces() {
        assert_eq!(lines("one two three", 7), vec!["one two", "three"]);
        assert_eq!(lines("one\n\ntwo", 20), vec!["one", "", "two"]);
        // A word longer than a line is cut, not lost.
        assert_eq!(lines("abcdefghij k", 4), vec!["abcd", "efgh", "ij k"]);
        assert_eq!(lines("", 10), vec![""]);
    }

    #[test]
    fn a_program_file_says_its_version_without_being_run() {
        let mut file = b"\x7fELF....".to_vec();
        file.extend_from_slice(b"\x01remvanta-version=1.2.3;");
        file.extend_from_slice(b"more");
        assert_eq!(version_in(&file), Some("1.2.3".into()));
        assert_eq!(version_in(b"\x7fELF no mark"), None);
        // Not a version: never taken for one.
        assert_eq!(version_in(b"\x01remvanta-version=../../x;"), None);
        assert_eq!(version_in(b"\x01remvanta-version=1.2.3"), None);
        // This very program carries its own.
        assert!(version_in(VERSION_MARK.as_bytes()).is_some());
    }

    #[test]
    fn an_administrators_command_goes_through_the_systems_own_question() {
        assert_eq!(
            as_administrator(Path::new("/opt/remvanta-service/AppRun"), "service-unattended off"),
            vec!["pkexec", "/opt/remvanta-service/AppRun", "service-unattended", "off"]
        );
    }
}
