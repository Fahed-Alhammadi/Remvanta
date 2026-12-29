//! The Windows side of the system service: what needs Windows itself. The decisions are in
//! `service.rs`; this file carries them out.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command as Program;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use remvanta_engine::{AudioMode, ClipboardMode, Config, Front, InputMode, UpdateConfig, Uuid};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_CALL_NOT_IMPLEMENTED, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, LocalFree, NO_ERROR, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, SecurityImpersonation, SetTokenInformation, TokenPrimary, TokenSessionId, TokenUIAccess,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_FLAG_FIRST_PIPE_INSTANCE, GetFileVersionInfoSizeW, GetFileVersionInfoW, PIPE_ACCESS_DUPLEX, VS_FIXEDFILEINFO,
    VerQueryValueW,
};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    SetNamedPipeHandleState,
};
use windows_sys::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTSDomainName, WTSFreeMemory, WTSGetActiveConsoleSessionId, WTSINFOEXW, WTSQuerySessionInformationW,
    WTSQueryUserToken, WTSSendMessageW, WTSSessionInfoEx, WTSUserName,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW, QueryServiceStatus,
    RegisterServiceCtrlHandlerExW, SC_MANAGER_CONNECT, SERVICE_ACCEPT_SESSIONCHANGE, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_AUTO_START, SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SESSIONCHANGE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_HANDLE,
    SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus, StartServiceCtrlDispatcherW,
};
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateEventW, CreateProcessAsUserW, GetCurrentProcess, GetCurrentProcessId, OpenEventW,
    OpenProcess, OpenProcessToken, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, STARTUPINFOW, SetEvent, TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
};

use super::banner::{self, Banner};
use super::talk::{self, Talk};
use super::{Step, VERSION, Word, host};
use crate::firewall;
use crate::paths::DEV;
use crate::trial::{self, Verdict};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn folder_from(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(fallback))
}

/// Set in a service that is being tried, and in its helper: they work in the folder of the
/// trial and touch nothing of the installed service's.
static TRIAL: OnceLock<PathBuf> = OnceLock::new();

fn state_dir() -> PathBuf {
    TRIAL.get().map_or_else(real_state_dir, |trial| trial::copied_state(trial))
}

/// Goes on inside the trial's folder, which the installed service made. Every folder on the
/// way to it must be the system's or the administrators' own.
fn enter_trial() -> Result<(), String> {
    let real = real_state_dir();
    let trial = super::trial_folder(&real);
    for folder in [&real, &real.join("service"), &trial, &trial::copied_state(&trial)] {
        folder_trusted(folder)?;
    }
    TRIAL.set(trial).map_err(|_| "twice".to_owned())
}

pub fn real_state_dir() -> PathBuf {
    super::machine_state_dir(&folder_from("ProgramData", r"C:\ProgramData"), DEV)
}

pub fn installed_exe() -> PathBuf {
    super::service_exe(&folder_from("ProgramW6432", r"C:\Program Files"), DEV)
}

pub fn system_tool(name: &str) -> PathBuf {
    folder_from("SystemRoot", r"C:\Windows").join("System32").join(name)
}

/// Runs the role and gives the process's exit code.
pub fn run(word: Word) -> i32 {
    match word {
        Word::App => 0,
        // Neither role goes on with a folder somebody else may have prepared.
        Word::Trial => tried(),
        Word::Helper if std::env::args().any(|word| word == super::TRIAL_HELPER) => match enter_trial() {
            Ok(()) => helper(),
            Err(error) => told(Err(error)),
        },
        Word::Service | Word::Helper if folder_trusted(&state_dir()).is_err() => 1,
        Word::Service => service(),
        Word::Helper => helper(),
        Word::Firewall(true) => told(Err(firewall::NOT_OPENED.into())),
        Word::Firewall(false) => {
            firewall::close(&firewall::rule_name(false, DEV));
            told(Ok("The firewall rule is removed.".into()))
        }
        Word::Wrong(text) => told(Err(text.into())),
        word => administrator(word),
    }
}

/// An administrator's command: for the app that waits at the other end of a pipe, or for a
/// person at a terminal.
fn administrator(word: Word) -> i32 {
    // The app has no console of its own. What is said on the way, such as the code, goes to the terminal.
    // SAFETY: no arguments to get wrong; without a terminal it does nothing.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(name) = talk::talk_name(&arguments) {
        return match open_talk(&name) {
            Ok(mut talk) => talk::attend(word, &mut talk, carry),
            Err(error) => told(Err(error)),
        };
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
            let new = !service_exists();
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
        Word::Direct => Err(super::DIRECT_GONE.into()),
        _ => Ok(String::new()),
    }
}

fn pipe_path(name: &str) -> String {
    format!(r"\\.\pipe\remvanta-{name}")
}

/// The administrator's end of the pipe. The app made it and runs with fewer rights, so it
/// may learn who this program is and nothing more: it cannot act in its name.
fn open_talk(name: &str) -> Result<Talk, String> {
    use std::os::windows::fs::OpenOptionsExt;
    const IDENTIFICATION_ONLY: u32 = 0x0001_0000;
    let pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(IDENTIFICATION_ONLY)
        .open(pipe_path(name))
        .map_err(|e| format!("the app does not answer: {e}"))?;
    let says = pipe.try_clone().map_err(|e| e.to_string())?;
    Ok(Talk { hears: Box::new(std::io::BufReader::new(pipe)), says: Box::new(says) })
}

/// The app's end of the pipe, made before the administrator's program is started. Only the
/// system and the administrators may open the other end, one time, from this computer.
fn make_talk(name: &str) -> Result<std::fs::File, String> {
    make_pipe(name, "D:P(A;;GA;;;SY)(A;;GA;;;BA)")
}

/// A pipe with one place, for whom the rule names. Nobody can have made it before.
fn make_pipe(name: &str, rule: &str) -> Result<std::fs::File, String> {
    use std::os::windows::io::FromRawHandle;
    let path = wide(&pipe_path(name));
    let rule = wide(rule);
    // SAFETY: both texts end in zero; the descriptor Windows makes is freed after use; the
    // handle is checked and then owned by the file.
    unsafe {
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(rule.as_ptr(), 1, &mut descriptor, null_mut()) == 0 {
            return Err("the pipe's rule could not be read".into());
        }
        let security =
            SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor, bInheritHandle: 0 };
        let handle = CreateNamedPipeW(
            path.as_ptr(),
            // Both ways also where one is used: Windows changes how a pipe waits only for one it may write to.
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            // Not waiting yet: see `joined`.
            PIPE_TYPE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            1 << 16,
            1 << 16,
            0,
            &security,
        );
        let error = GetLastError();
        LocalFree(descriptor);
        if handle == INVALID_HANDLE_VALUE {
            return Err(format!("no private pipe could be made ({error})"));
        }
        Ok(std::fs::File::from_raw_handle(handle))
    }
}

/// Waits until a program is at the other end. From then on reading and writing wait for each other.
fn wait_for_other_end(pipe: &std::fs::File, at_most: Duration) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    let started = Instant::now();
    loop {
        // SAFETY: the pipe is open, and asked only whether someone is at the other end.
        let there = unsafe {
            ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) == 0 && matches!(GetLastError(), ERROR_PIPE_CONNECTED | ERROR_NO_DATA)
        };
        if there {
            break;
        }
        if started.elapsed() > at_most {
            return Err("The other program did not start.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // SAFETY: the pipe is open and the mode lives through the call.
    if unsafe { SetNamedPipeHandleState(pipe.as_raw_handle(), &PIPE_WAIT, null(), null()) } == 0 {
        return Err("the private pipe could not be used".into());
    }
    Ok(())
}

/// Waits until the administrator's program is at the other end.
fn joined(pipe: std::fs::File) -> Result<Talk, String> {
    wait_for_other_end(&pipe, Duration::from_secs(60))?;
    let says = pipe.try_clone().map_err(|e| e.to_string())?;
    Ok(Talk { hears: Box::new(std::io::BufReader::new(pipe)), says: Box::new(says) })
}

/// Starts one of the administrator's commands and hears what came of it. `service`: with the
/// service's own program, else with this very one. Windows asks for an administrator.
pub fn converse(service: bool, words: &str) -> Result<(), String> {
    let program = if service { installed_exe() } else { std::env::current_exe().map_err(|e| e.to_string())? };
    let name = remvanta_engine::Uuid::new_v4().simple().to_string();
    let pipe = make_talk(&name)?;
    // Comes back once the administrator has answered.
    as_administrator(&program, &format!("{words} --talk={name}"))?;
    let mut both = joined(pipe)?;
    // The first thing it says is whether its own command worked.
    both.answer().map(drop)
}

/// Whether the web page shows the same code. A terminal does not wait for this program and would take
/// the typed answer itself, so a window asks. Where the input was given with the command (a script, SSH),
/// that is read.
fn same_code(code: &str) -> Result<bool, String> {
    use std::io::IsTerminal;
    use std::os::windows::io::AsRawHandle;
    let input = std::io::stdin();
    if !input.as_raw_handle().is_null() && !input.is_terminal() {
        return host::same_code_typed(code);
    }
    let (text, title) = (wide(&host::same_code_question(code)), wide("Remvanta"));
    let kind = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST;
    // SAFETY: both texts end with a zero and live until the call returns.
    match unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), kind) } {
        0 => Err("Nobody could be asked whether the code is the same. Run this in a terminal on the PC.".into()),
        answer => Ok(answer == IDYES),
    }
}

/// An administrator's command says what happened, in the terminal it was typed in.
fn told(result: Result<String, String>) -> i32 {
    // SAFETY: no arguments to get wrong; without a terminal it does nothing.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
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

// ---------------------------------------------------------------- the administrator's commands

fn tool(name: &str, arguments: &[&str]) -> Result<String, String> {
    let output = Program::new(system_tool(name)).args(arguments).output().map_err(|e| format!("{name}: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() { Ok(text) } else { Err(format!("{name} {}: {text}", arguments.first().unwrap_or(&""))) }
}

fn service_exists() -> bool {
    tool("sc.exe", &["query", super::service_name(DEV)]).is_ok()
}

/// Whether the computer's folder may be trusted: a real folder (not a link to somewhere
/// else) that the system or the administrators own. Every user may make folders in
/// ProgramData, so one that was there first could belong to anybody.
fn folder_trusted(folder: &Path) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;
    const REPARSE_POINT: u32 = 0x400;
    let about = std::fs::symlink_metadata(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    if !about.is_dir() || about.file_attributes() & REPARSE_POINT != 0 {
        return Err(format!("{} is not a plain folder", folder.display()));
    }
    let path = wide(&folder.to_string_lossy());
    let mut owner: PSID = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: the path ends in zero; Windows gives a descriptor that is freed below, and
    // `owner` points into it. The text Windows makes of the owner is freed too.
    let name = unsafe {
        let failed = GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        if failed != 0 || owner.is_null() {
            return Err(format!("the owner of {} cannot be read ({failed})", folder.display()));
        }
        let mut text: *mut u16 = null_mut();
        let made = ConvertSidToStringSidW(owner, &mut text);
        let name = if made != 0 && !text.is_null() {
            let length = (0..).take_while(|&i| *text.add(i) != 0).count();
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
            LocalFree(text.cast());
            name
        } else {
            String::new()
        };
        LocalFree(descriptor);
        name
    };
    if super::owner_trusted(&name) {
        Ok(())
    } else {
        Err(format!("{} was not made by an administrator (its owner is {name}). Remove that folder and run this again.", folder.display()))
    }
}

/// The computer's own folder, for administrators and the system only. Nothing is inherited
/// from the folder above, which every user may write to. A new folder is made closed in one
/// step. One that is already there is used only when the system or the administrators own
/// it, and everything in it is then given back to them.
fn make_state_dir() -> Result<PathBuf, String> {
    let folder = state_dir();
    let path = wide(&folder.to_string_lossy());
    let rule = wide(super::STATE_FOLDER_SECURITY);
    // SAFETY: both texts end in zero; the descriptor Windows makes is freed after use.
    let made = unsafe {
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(rule.as_ptr(), 1, &mut descriptor, null_mut()) == 0 {
            return Err(format!("the folder's rule could not be read ({})", GetLastError()));
        }
        let security =
            SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor, bInheritHandle: 0 };
        let made = CreateDirectoryW(path.as_ptr(), &security);
        let error = GetLastError();
        LocalFree(descriptor);
        if made == 0 && error != ERROR_ALREADY_EXISTS {
            return Err(format!("{}: error {error}", folder.display()));
        }
        made != 0
    };
    if made {
        return Ok(folder);
    }
    folder_trusted(&folder)?;
    let name = folder.to_string_lossy();
    // S-1-5-18 is the system, S-1-5-32-544 the administrators: the same on every Windows.
    tool("icacls.exe", &[&name, "/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "/grant:r", "*S-1-5-32-544:(OI)(CI)F"])?;
    // What is inside goes back to the administrators and takes the folder's rule, whoever
    // put it there. /L: a link is changed itself, never what it points to.
    tool("icacls.exe", &[&name, "/setowner", "*S-1-5-32-544", "/T", "/C", "/L", "/Q"])?;
    if std::fs::read_dir(&folder).is_ok_and(|mut inside| inside.next().is_some()) {
        tool("icacls.exe", &[&format!("{name}\\*"), "/reset", "/T", "/C", "/L", "/Q"])?;
    }
    folder_trusted(&folder)?;
    Ok(folder)
}

fn status_file() -> PathBuf {
    state_dir().join("status").join("status.json")
}

/// The one folder inside that every user of the PC may read, for the app to show what the
/// service is doing. Nothing secret is written there.
fn make_status_dir() -> Result<(), String> {
    let folder = state_dir().join("status");
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    // S-1-5-32-545 is the users of this PC. They read; only the system and administrators write.
    tool(
        "icacls.exe",
        &[
            &folder.to_string_lossy(),
            "/inheritance:r",
            "/grant:r",
            "*S-1-5-18:(OI)(CI)F",
            "/grant:r",
            "*S-1-5-32-544:(OI)(CI)F",
            "/grant:r",
            "*S-1-5-32-545:(OI)(CI)R",
        ],
    )
    .map(|_| ())
}

/// Whether the service runs, and whether it starts with Windows. Any user may ask Windows this.
pub fn alive() -> (bool, bool) {
    let name = wide(super::service_name(DEV));
    // SAFETY: the name ends in zero and every handle is closed once. The settings are written into
    // a buffer of eight-byte words, whose size is given in bytes.
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return (false, false);
        }
        let service = OpenServiceW(manager, name.as_ptr(), SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG);
        CloseServiceHandle(manager);
        if service.is_null() {
            return (false, false);
        }
        let mut status: SERVICE_STATUS = std::mem::zeroed();
        let runs =
            QueryServiceStatus(service, &mut status) != 0 && matches!(status.dwCurrentState, SERVICE_RUNNING | SERVICE_START_PENDING);
        // Windows gives no more than this for a service.
        let mut settings = [0u64; 1024];
        let mut needed = 0u32;
        let about = settings.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        let starts = QueryServiceConfigW(service, about, size_of_val(&settings) as u32, &mut needed) != 0
            && (*about).dwStartType == SERVICE_AUTO_START;
        CloseServiceHandle(service);
        (runs, starts)
    }
}

/// The version of the service's own program, if it is there.
pub fn installed_version() -> Option<String> {
    file_version(&installed_exe())
}

/// What the service says about itself, for the app. None when it has not said anything.
pub fn read_status() -> Option<super::Status> {
    serde_json::from_slice(&std::fs::read(status_file()).ok()?).ok()
}

/// Starts one of the administrator's commands with the service's own program, which only
/// administrators can change. Windows asks for an administrator.
pub fn elevate(arguments: &str) -> Result<(), String> {
    as_administrator(&installed_exe(), arguments)
}

/// Starts a program after Windows asked for an administrator. Does not wait for it.
pub fn as_administrator(program: &Path, arguments: &str) -> Result<(), String> {
    let (verb, program, arguments) = (wide("runas"), wide(&program.to_string_lossy()), wide(arguments));
    // SAFETY: every text ends in zero and lives through the call.
    let result = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), program.as_ptr(), arguments.as_ptr(), null(), 0) };
    if result as usize > 32 { Ok(()) } else { Err("Windows did not start it. An administrator must agree.".into()) }
}

/// One of the administrator's switches. The helper holds the
/// PC's identity, so the wish is left for it, as with adding the PC.
fn set(what: &str, on: bool) -> Result<String, String> {
    if !service_exists() {
        return Err("Install the service first: remvanta service-install".into());
    }
    host::set(&state_dir(), what, on, || host::stands(read_status().as_ref(), what, on), Duration::from_secs(15))
}

fn leave() -> Result<String, String> {
    if !service_exists() {
        return Err("There is no Remvanta service on this PC.".into());
    }
    host::leave(&state_dir(), read_status, Duration::from_secs(20))
}

const POLICIES: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const SAS: &str = "SoftwareSASGeneration";

fn sas_setting() -> Option<u32> {
    let text = tool("reg.exe", &["query", POLICIES, "/v", SAS]).ok()?;
    let value = text.split_whitespace().last()?.strip_prefix("0x")?;
    u32::from_str_radix(value, 16).ok()
}

/// Lets services ask Windows for Ctrl+Alt+Delete, and notes what the setting was, so that
/// removing the service puts it back.
fn allow_sas(folder: &Path) -> Result<(), String> {
    let before = sas_setting();
    let Some(value) = super::sas_policy(before) else { return Ok(()) };
    let note = folder.join("service").join("sas-before");
    if !note.exists() {
        std::fs::create_dir_all(folder.join("service")).map_err(|e| e.to_string())?;
        std::fs::write(&note, before.map_or("none".into(), |value| value.to_string())).map_err(|e| e.to_string())?;
    }
    tool("reg.exe", &["add", POLICIES, "/v", SAS, "/t", "REG_DWORD", "/d", &value.to_string(), "/f"]).map(drop)
}

fn restore_sas(folder: &Path) {
    let note = folder.join("service").join("sas-before");
    let Ok(before) = std::fs::read_to_string(&note) else { return };
    let _ = match before.trim().parse::<u32>() {
        Ok(value) => tool("reg.exe", &["add", POLICIES, "/v", SAS, "/t", "REG_DWORD", "/d", &value.to_string(), "/f"]),
        Err(_) => tool("reg.exe", &["delete", POLICIES, "/v", SAS, "/f"]),
    };
    let _ = std::fs::remove_file(note);
}

fn stop_service() {
    let name = super::service_name(DEV);
    let _ = tool("sc.exe", &["stop", name]);
    // It ends its helper first, and a trial if one runs.
    for _ in 0..80 {
        match tool("sc.exe", &["query", name]) {
            Ok(text) if !text.contains("STOPPED") => std::thread::sleep(Duration::from_millis(250)),
            _ => break,
        }
    }
}

/// Tried for ten seconds: a virus scanner, or a program that is just ending, may hold a file for a moment.
fn patiently(mut work: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match work() {
            Err(_) if tries < 40 => tries += 1,
            done => return done,
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Puts `next` in the place of `target`. The program that was there stays as `old`. It is renamed and not
/// written over, so there is a whole one at every moment.
fn put_in_place(next: &Path, target: &Path, old: &Path) -> Result<(), String> {
    if target.exists() {
        patiently(|| std::fs::rename(target, old)).map_err(|e| format!("move the old program away: {e}"))?;
    }
    patiently(|| std::fs::rename(next, target)).map_err(|e| {
        let _ = std::fs::rename(old, target);
        format!("put the program in place: {e}")
    })
}

/// Copies this program next to where the service's lives, and waits until it is on the disk.
fn own_copy(own: &Path, next: &Path) -> Result<(), String> {
    let folder = next.parent().ok_or("no folder for the service")?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e} (run this as an administrator)", folder.display()))?;
    std::fs::copy(own, next)
        .and_then(|_| std::fs::OpenOptions::new().write(true).open(next)?.sync_all())
        .map_err(|e| format!("{}: {e} (run this as an administrator)", next.display()))
}

fn install() -> Result<String, String> {
    let name = super::service_name(DEV);
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = installed_exe();
    let newer = || service_exists() && own != target && super::keeps_program(installed_version().as_deref(), VERSION);
    let start = || {
        tool("sc.exe", &["config", name, "start=", "auto"])?;
        if !tool("sc.exe", &["query", name])?.contains("RUNNING") {
            tool("sc.exe", &["start", name])?;
        }
        Ok(())
    };
    let stays = format!("{} is running. Its program is newer than this one and stays.", super::display_name(DEV));
    if newer() {
        start()?;
        return Ok(stays);
    }
    // The service that is there, to be as it was again when something fails.
    let (had, alive) = (service_exists(), alive());
    // Not the name the service's own updates use: it still runs while this one is written.
    let (next, old) = (target.with_extension("setup.exe"), target.with_extension("old.exe"));
    let moved = std::cell::Cell::new(false);
    let done = super::exchange_program(
        || {
            if state_dir().exists() {
                folder_trusted(&state_dir())?;
            }
            // Started from the service's own copy, it is in place already.
            if own == target { Ok(()) } else { own_copy(&own, &next) }
        },
        || {
            if had {
                stop_service();
            }
            if own != target && old.exists() {
                let _ = patiently(|| std::fs::remove_file(&old));
            }
        },
        newer,
        start,
        |()| {
            if own != target {
                super::old_is_gone(&old)?;
                moved.set(true);
                put_in_place(&next, &target, &old)?;
            }
            set_going(name, &target)
        },
        || {
            if !had {
                // There was none: a half of one would only be in the way.
                let _ = uninstall();
                return;
            }
            stop_service();
            super::bring_back(moved.get(), &target, &old, &next, |from, to| patiently(|| std::fs::rename(from, to)));
            // Everybody may read again how the service stands, also when that was cut short.
            let _ = make_status_dir();
            if alive.0 || alive.1 {
                let _ = tool("sc.exe", &["start", name]);
            }
        },
    );
    // Where nothing could be put back it is the only program left.
    if !had || target.exists() {
        let _ = std::fs::remove_file(&next);
    }
    let kept = done?;
    let _ = std::fs::remove_file(&old);
    if kept {
        return Ok(stays);
    }
    Ok(format!("{} is installed and running.", super::display_name(DEV)))
}

/// Everything around the program: its folders, what Windows is told, and the start.
fn set_going(name: &str, target: &Path) -> Result<(), String> {
    let state = make_state_dir()?;
    make_status_dir()?;
    allow_sas(&state)?;
    let command = super::command_line(target, "service");
    if service_exists() {
        tool("sc.exe", &["config", name, "binPath=", &command, "start=", "auto"])?;
    } else {
        tool("sc.exe", &["create", name, "binPath=", &command, "start=", "auto", "DisplayName=", super::display_name(DEV)])?;
    }
    tool(
        "sc.exe",
        &["description", name, "Lets people you allowed reach this PC with Remvanta before anyone has signed in and while it is locked."],
    )?;
    // Started again if it ever ends by itself: after 5 s, 5 s, then a minute.
    tool("sc.exe", &["failure", name, "reset=", "86400", "actions=", "restart/5000/restart/5000/restart/60000"])?;
    tool("sc.exe", &["start", name]).map(drop)
}

fn uninstall() -> Result<String, String> {
    let name = super::service_name(DEV);
    if service_exists() {
        stop_service();
        tool("sc.exe", &["delete", name])?;
    }
    firewall::close(&firewall::rule_name(true, DEV));
    restore_sas(&state_dir());
    // Its last word would be taken for the next one's.
    if folder_trusted(&state_dir()).is_ok() {
        let _ = std::fs::remove_file(status_file());
    }
    if let Some(folder) = installed_exe().parent() {
        // The helper may need a moment to be gone before its file can be.
        for _ in 0..20 {
            if std::fs::remove_dir_all(folder).is_ok() || !folder.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(format!("{} is removed. This PC's identity stays in {}.", super::display_name(DEV), state_dir().display()))
}

/// Adds the computer to a server. The helper does it, not this command: the computer's key
/// belongs to the system's account, and a key made here would belong to the administrator.
/// `--ask` on the command: the PC is added with "connect when nobody is here" off.
fn asks() -> bool {
    super::asks(&std::env::args().collect::<Vec<_>>())
}

/// Whether this command waits until the PC is added, and can ask whoever started it.
fn waits() -> bool {
    !std::env::args().any(|word| word == super::NO_WAIT)
}

fn join(server: &str, name: Option<&str>, ask: bool) -> Result<String, String> {
    if !service_exists() {
        return Err("Install the service first: remvanta service-install".into());
    }
    host::join(&state_dir(), server, name, ask, waits(), same_code)
}

// ---------------------------------------------------------------- Ctrl+Alt+Delete

/// The signal between the helper and the service. Made by the service, so only the system
/// and administrators can open it: a normal user of the PC cannot raise it.
fn sas_signal_name() -> Vec<u16> {
    wide(&format!(r"Global\{}Sas", super::service_name(DEV)))
}

/// The helper's side: raises the signal.
fn ask_for_sas() {
    /// The right to set an event (EVENT_MODIFY_STATE).
    const MODIFY: u32 = 0x0002;
    // SAFETY: the name ends in zero; the handle is closed here.
    unsafe {
        let signal = OpenEventW(MODIFY, 0, sas_signal_name().as_ptr());
        if !signal.is_null() {
            SetEvent(signal);
            CloseHandle(signal);
        }
    }
}

/// The service's side: waits for the signal and asks Windows for Ctrl+Alt+Delete each time.
/// Windows does it only for a service, and only where its setting allows services to ask.
fn serve_sas() {
    type SendSas = unsafe extern "system" fn(i32);
    std::thread::spawn(|| {
        // SAFETY: the library is Windows' own, loaded from the system folder only; SendSAS
        // takes one number (0: not on behalf of the signed-in person). The event and the
        // library live as long as the service.
        unsafe {
            let signal = CreateEventW(null(), 0, 0, sas_signal_name().as_ptr());
            // A signal that was there before the service made it is somebody else's.
            if !signal.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
                remvanta_engine::note("service: another program holds the Ctrl+Alt+Delete signal, so it is not passed on");
                return;
            }
            let module = LoadLibraryExW(wide("sas.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if signal.is_null() || module.is_null() {
                remvanta_engine::note("service: Ctrl+Alt+Delete cannot be passed on here");
                return;
            }
            let Some(function) = GetProcAddress(module, c"SendSAS".as_ptr().cast()) else { return };
            let send: SendSas = std::mem::transmute(function);
            while WaitForSingleObject(signal, u32::MAX) == 0 {
                send(0);
                remvanta_engine::note("service: Ctrl+Alt+Delete was asked of Windows");
            }
        }
    });
}

// ---------------------------------------------------------------- Windows+L

/// Locks the session this helper runs in. Only a person's own desktop can be locked: at the lock and sign-in
/// screens, or with a question for an administrator in front, nothing happens.
fn lock_screen() {
    if !own_desk_in_front() {
        return remvanta_engine::note("helper: Windows+L did nothing, nobody's own desktop is in front");
    }
    // SAFETY: no arguments. It only asks: Windows locks a moment later.
    if unsafe { LockWorkStation() } == 0 {
        // SAFETY: it reads this thread's last error.
        return remvanta_engine::note(&format!("helper: Windows does not lock the screen ({})", unsafe { GetLastError() }));
    }
    remvanta_engine::note("helper: Windows was asked to lock the screen");
}

// ---------------------------------------------------------------- the service's own updates

/// A new version that is ready to be tried: its number and its program.
type Ready = (String, PathBuf);

/// Left by the thread that looks for updates for the service's own loop, which owns the
/// helper and must stop it for a trial.
static READY: super::Slot<Ready> = super::Slot::new();

fn busy_note() -> PathBuf {
    state_dir().join("busy")
}

/// Where updates come from. A development build never asks the real feed by itself: it
/// looks only where a test told it to, in a file only administrators can write.
fn update_config(folder: &Path) -> Option<UpdateConfig> {
    if !DEV {
        return Some(UpdateConfig::released());
    }
    let text = std::fs::read_to_string(folder.join("update-test.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(UpdateConfig { feed: value["feed"].as_str()?.into(), public_key: value["public_key"].as_str()?.into(), executable: None })
}

/// The version a program file says it is ("0.5.1.0"), from what Windows keeps in the file.
fn file_version(file: &Path) -> Option<String> {
    let path = wide(&file.to_string_lossy());
    // SAFETY: the path ends in zero, the buffer has the size Windows asked for, and the
    // pointer Windows gives points into that buffer, which lives until the end.
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), null_mut());
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let mut found: *mut core::ffi::c_void = null_mut();
        let mut length = 0u32;
        if VerQueryValueW(data.as_ptr().cast(), wide("\\").as_ptr(), &mut found, &mut length) == 0
            || found.is_null()
            || (length as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let fixed = std::ptr::read_unaligned(found as *const VS_FIXEDFILEINFO);
        let (high, low) = (fixed.dwFileVersionMS, fixed.dwFileVersionLS);
        Some(format!("{}.{}.{}.{}", high >> 16, high & 0xFFFF, low >> 16, low & 0xFFFF))
    }
}

/// Looks for a newer version and takes the program out of its signed installer, next to this
/// one's.
fn fetch_update(took: &std::cell::Cell<bool>) -> Result<Option<Ready>, String> {
    let folder = state_dir().join("service");
    let Some(config) = update_config(&folder) else { return Ok(None) };
    let taken = folder.join("updated-to");
    let before = std::fs::read_to_string(&taken).ok();
    let tries = trial::remembered(&folder);
    let wanted = |offered: &str| {
        took.set(super::worth_taking(offered, before.as_deref()) && trial::may_try(tries.as_ref(), offered, trial::now()));
        took.get()
    };
    let Some((version, installer)) = remvanta_engine::update::fetch(&config, VERSION, wanted).map_err(|e| format!("{e:#}"))? else {
        return Ok(None);
    };
    let work = folder.join("update");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let setup = work.join("Setup.exe");
    std::fs::write(&setup, installer).map_err(|e| e.to_string())?;
    let out = work.join("out");
    let mut run = Program::new(&setup);
    for argument in super::extract_arguments(&out) {
        // As it is: the installer reads the folder to the end of the line, without quotes.
        run.raw_arg(argument);
    }
    let status = run.status().map_err(|e| format!("the installer: {e}"))?;
    let new = out.join("Remvanta.exe");
    if !status.success() || !new.is_file() {
        let error = format!("the installer of {version} gave no program ({status})");
        trial::postpone(&folder, &version, false);
        return Err(error);
    }
    // The signature covers the file, not the number the feed gave it: the program says itself
    // which version it is.
    super::swap_allowed(&version, file_version(&new).as_deref(), VERSION)?;
    // Next to the installed one, in the folder only administrators can write.
    let next = std::env::current_exe().map_err(|e| e.to_string())?.with_extension("new.exe");
    // On the disk before anything runs from it: afterwards Windows lets nobody write to it, and
    // a power cut right after the exchange must not find half of it.
    std::fs::copy(&new, &next)
        .and_then(|_| std::fs::OpenOptions::new().write(true).open(&next)?.sync_all())
        .map_err(|e| format!("copy the new program: {e}"))?;
    let _ = std::fs::remove_dir_all(&work);
    Ok(Some((version, next)))
}

/// Ends a helper that a broken version left behind, and waits until it is gone: Windows does
/// not remove the file of a program that runs. Only a process that runs from that file: the
/// number may belong to another one by now.
fn end_left_helper(trial: &Path, tried: &Path) {
    let Some(pid) = std::fs::read_to_string(trial::helper_pid(trial)).ok().and_then(|text| text.parse::<u32>().ok()) else { return };
    // SAFETY: the handle is closed once; the buffer's length is given and written back.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return;
        }
        let mut path = vec![0u16; 1024];
        let mut length = path.len() as u32;
        let known = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length) != 0;
        let path = String::from_utf16_lossy(&path[..length as usize]);
        if known && path.eq_ignore_ascii_case(&tried.to_string_lossy()) && WaitForSingleObject(process, 2_000) == WAIT_TIMEOUT {
            TerminateProcess(process, 1);
            WaitForSingleObject(process, 5_000);
        }
        CloseHandle(process);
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
fn try_and_install((version, next): &Ready, needs: trial::Needs) -> Result<bool, String> {
    let (state, folder) = (state_dir(), state_dir().join("service"));
    let trial = super::trial_folder(&state);
    let verdict = trial::run(Program::new(next).arg(super::TRIAL), &trial, &folder, version, needs, &|| STOP.load(Ordering::SeqCst));
    end_left_helper(&trial, next);
    trial::remove_folder(&trial);
    if verdict != Verdict::Works {
        return Ok(false);
    }
    // A running program cannot be overwritten, but it can be renamed. The new one is copied
    // next to it already, so that no moment has no program at all for longer than two renames.
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = own.with_extension("old.exe");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&own, &old).map_err(|e| format!("move the old program away: {e}"))?;
    if let Err(error) = std::fs::rename(next, &own) {
        let _ = std::fs::rename(&old, &own);
        return Err(format!("put the new program in place: {error}"));
    }
    let _ = std::fs::write(folder.join("updated-to"), version);
    remvanta_engine::note(&format!("service: version {version} is in place, starting again as it"));
    Ok(true)
}

fn serve_updates() {
    std::thread::spawn(|| {
        let mut looks = super::Looks::default();
        loop {
            if !READY.taken()
                && looks.now(busy_note().exists())
                && let Some(ready) = looks.look(fetch_update)
            {
                READY.put(ready);
                WAKE.1.notify_all();
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}

// ---------------------------------------------------------------- the service

static STOP: AtomicBool = AtomicBool::new(false);
static WAKE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
static STATUS: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

fn report(state: u32) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_SESSIONCHANGE
        } else {
            0
        },
        dwWin32ExitCode: NO_ERROR,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: if state == SERVICE_RUNNING || state == SERVICE_STOPPED { 0 } else { 10_000 },
    };
    // SAFETY: the handle came from RegisterServiceCtrlHandlerExW and `status` is valid.
    unsafe { SetServiceStatus(STATUS.load(Ordering::SeqCst) as SERVICE_STATUS_HANDLE, &status) };
}

unsafe extern "system" fn control(code: u32, _kind: u32, _data: *mut core::ffi::c_void, _context: *mut core::ffi::c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING);
            STOP.store(true, Ordering::SeqCst);
            WAKE.1.notify_all();
            NO_ERROR
        }
        // Someone signed in or out, or another session took the screen: look now.
        SERVICE_CONTROL_SESSIONCHANGE => {
            WAKE.1.notify_all();
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

/// A helper the service started.
struct Helper {
    process: HANDLE,
    session: u32,
    started: Instant,
}

impl Helper {
    fn alive(&self) -> bool {
        // SAFETY: the handle is ours until `drop`.
        unsafe { WaitForSingleObject(self.process, 0) == WAIT_TIMEOUT }
    }

    fn stop(&self) {
        // SAFETY: as above.
        unsafe {
            TerminateProcess(self.process, 0);
            WaitForSingleObject(self.process, 5_000);
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // SAFETY: closed once.
        unsafe { CloseHandle(self.process) };
    }
}

/// Starts this program again as the helper: as the system, inside `session`.
fn start_helper(session: u32) -> Result<Helper, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = super::command_line(&exe, "helper");
    if TRIAL.get().is_some() {
        command = format!("{command} {}", super::TRIAL_HELPER);
    }
    let mut command = wide(&command);
    // The helper starts on the session's normal desktop and follows the one on screen itself.
    let mut desktop = wide(r"winsta0\default");
    // SAFETY: every pointer is valid for its call, and every handle opened here is closed here
    // except the process's, which the `Helper` owns.
    unsafe {
        let mut own: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), 0xF01FF, &mut own) == 0 {
            return Err(format!("OpenProcessToken {}", GetLastError()));
        }
        let mut copy: HANDLE = null_mut();
        let copied = DuplicateTokenEx(own, 0x0200_0000, null(), SecurityImpersonation, TokenPrimary, &mut copy);
        CloseHandle(own);
        if copied == 0 {
            return Err(format!("DuplicateTokenEx {}", GetLastError()));
        }
        if SetTokenInformation(copy, TokenSessionId, &session as *const u32 as *const _, 4) == 0 {
            let error = GetLastError();
            CloseHandle(copy);
            return Err(format!("SetTokenInformation {error} (the service must run as the system)"));
        }
        // The helper reads what comes from the network. It keeps the system's name, which
        // the protected screens ask for, but none of the system's special rights.
        let mut lean: HANDLE = null_mut();
        let restricted = CreateRestrictedToken(copy, DISABLE_MAX_PRIVILEGE, 0, null(), 0, null(), 0, null(), &mut lean);
        let error = GetLastError();
        CloseHandle(copy);
        if restricted == 0 {
            return Err(format!("CreateRestrictedToken {error}"));
        }
        let copy = lean;
        // Else Windows' own pages over the whole screen (an offer after a restart, all windows side by side)
        // would stand above the banner, and nobody at the PC could see or end the connection there.
        let above = 1u32;
        if SetTokenInformation(copy, TokenUIAccess, &above as *const u32 as *const _, 4) == 0 {
            remvanta_engine::note(&format!("service: the banner cannot stand above Windows' own pages ({})", GetLastError()));
        }
        let mut startup: STARTUPINFOW = std::mem::zeroed();
        startup.cb = size_of::<STARTUPINFOW>() as u32;
        startup.lpDesktop = desktop.as_mut_ptr();
        let mut made: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessAsUserW(
            copy,
            null(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NO_WINDOW,
            null(),
            null(),
            &startup,
            &mut made,
        );
        let error = GetLastError();
        CloseHandle(copy);
        if ok == 0 {
            return Err(format!("CreateProcessAsUserW {error}"));
        }
        CloseHandle(made.hThread);
        if let Some(trial) = TRIAL.get() {
            let _ = std::fs::write(trial::helper_pid(trial), made.dwProcessId.to_string());
        }
        Ok(Helper { process: made.hProcess, session, started: Instant::now() })
    }
}

unsafe extern "system" fn service_main(_count: u32, _arguments: *mut *mut u16) {
    let name = wide(super::service_name(DEV));
    // SAFETY: the name ends in zero and `control` lives as long as the program.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(control), null()) };
    if handle.is_null() {
        return;
    }
    STATUS.store(handle as *mut _, Ordering::SeqCst);
    report(SERVICE_START_PENDING);
    // Its own log, next to the helper's: two programs never write one file.
    remvanta_engine::log_to(&state_dir().join("service"));
    remvanta_engine::note(&format!("service: {} started", VERSION));
    report(SERVICE_RUNNING);
    serve_sas();
    // What an update or a trial left behind.
    if let Ok(own) = std::env::current_exe() {
        for left in ["old.exe", "new.exe"] {
            let _ = std::fs::remove_file(own.with_extension(left));
        }
    }
    let folder = state_dir().join("service");
    trial::settle(&folder, &folder, VERSION);
    serve_updates();
    keep_helper();
    remvanta_engine::note("service: stopped");
    report(SERVICE_STOPPED);
}

/// This program is not installed yet: the service that is started it as its child, to see
/// whether it works on this PC. Windows knows nothing of it.
fn tried() -> i32 {
    if let Err(error) = enter_trial() {
        return told(Err(error));
    }
    trial::stay(|| {
        STOP.store(true, Ordering::SeqCst);
        WAKE.1.notify_all();
    });
    // Where its helper says how it stands, as the installed one does.
    if let Some(folder) = status_file().parent()
        && let Err(error) = std::fs::create_dir_all(folder)
    {
        return told(Err(error.to_string()));
    }
    remvanta_engine::log_to(&state_dir().join("service"));
    remvanta_engine::note(&format!("service: {VERSION} started, to be tried"));
    keep_helper();
    0
}

/// The service's own work, until it is stopped: one helper in the session that owns the
/// screen, and a new version when one is ready.
fn keep_helper() {
    let mut helper: Option<Helper> = None;
    let mut workers = Workers::new();
    // What an earlier run left is about workers that are gone.
    let _ = TRIAL.get().is_none().then(|| std::fs::remove_dir_all(wishes()));
    let mut failures = 0u32;
    let mut not_before = Instant::now();
    while !STOP.load(Ordering::SeqCst) {
        let alive = helper.as_ref().is_some_and(Helper::alive);
        let ready = READY.take(|waited| super::settled(alive, read_status().as_ref(), waited));
        if let Some(ready) = ready {
            // Someone may have connected during the download. The next look takes it.
            if !busy_note().exists() {
                let needs = super::needs(alive, true, read_status().as_ref());
                let tried = prepare_trial(&ready.0).and_then(|()| {
                    if let Some(helper) = helper.take() {
                        helper.stop();
                    }
                    try_and_install(&ready, needs)
                });
                match tried {
                    // No "stopped" is reported: to Windows the service failed, and it starts it again.
                    Ok(true) => std::process::exit(1),
                    Ok(false) => {}
                    Err(error) => remvanta_engine::note(&format!("service: the update was not installed: {error}")),
                }
            }
            // Windows lets go of it a moment after its last process has ended.
            for _ in 0..20 {
                if std::fs::remove_file(&ready.1).is_ok() || !ready.1.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        READY.done();
        if let Some(ended) = helper.take_if(|helper| !helper.alive()) {
            // A helper that ended within seconds could not run: the next one waits longer.
            failures = if ended.started.elapsed() < Duration::from_secs(20) { failures + 1 } else { 0 };
            not_before = Instant::now() + super::wait_before_start(failures);
            remvanta_engine::note(&format!("service: the helper in session {} ended", ended.session));
        }
        take_files_wishes(helper.as_ref().filter(|_| TRIAL.get().is_none()).map(|helper| helper.session), &mut workers);
        // SAFETY: no arguments.
        let console = unsafe { WTSGetActiveConsoleSessionId() };
        match super::step(console, helper.as_ref().map(|helper| helper.session)) {
            Step::Stop => {
                if let Some(old) = helper.take() {
                    old.stop();
                    remvanta_engine::note(&format!(
                        "service: the helper in session {} was stopped, session {console} has the screen",
                        old.session
                    ));
                }
                continue;
            }
            Step::Start(session) if Instant::now() >= not_before => match start_helper(session) {
                Ok(started) => {
                    remvanta_engine::note(&format!("service: helper started in session {session}"));
                    helper = Some(started);
                }
                Err(error) => {
                    failures += 1;
                    not_before = Instant::now() + super::wait_before_start(failures);
                    remvanta_engine::note(&format!("service: the helper could not start in session {session}: {error}"));
                }
            },
            _ => {}
        }
        // No session has the screen for a moment while Windows changes between two.
        if let Some(trial) = TRIAL.get().filter(|_| console != u32::MAX) {
            let alive = helper.as_ref().is_some_and(Helper::alive);
            let status = read_status().filter(|status| !status.version.is_empty());
            trial::tell(trial, &super::works(VERSION, alive, true, status.as_ref()));
        }
        let guard = WAKE.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = WAKE.1.wait_timeout(guard, Duration::from_secs(1));
    }
    if let Some(helper) = helper.take() {
        helper.stop();
    }
}

fn service() -> i32 {
    let mut name = wide(super::service_name(DEV));
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW { lpServiceName: null_mut(), lpServiceProc: None },
    ];
    // SAFETY: the table ends with an empty entry and lives until the call returns, which
    // is when the service has stopped.
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        // Not started by Windows: a person typed the word.
        return told(Err("This word is for Windows itself. To set the service up: remvanta service-install".into()));
    }
    0
}

// ---------------------------------------------------------------- the helper

fn config(state_dir: PathBuf) -> Config {
    let os = os_info::get();
    Config {
        state_dir,
        platform: "windows".into(),
        // The mark at its end tells the console that this PC takes Ctrl+Alt+Del.
        os_version: super::system_name(&format!("{} {}", os.os_type(), os.version())),
        app_version: VERSION.into(),
        computer_name: gethostname::gethostname().to_string_lossy().into_owned(),
        can_host: true,
        input: InputMode::System,
        // The clipboard belongs to the session the helper runs in, so it is the one of the
        // person signed in there. A file sent here goes to the Downloads every user shares.
        // Both only when the group's rules grant them, as for the app.
        clipboard: ClipboardMode::System,
        files_dir: received_files(),
        files_worker: Some(remvanta_engine::Worker(std::sync::Arc::new(AtTheScreen))),
        test_pattern: false,
        fail_capture: false,
        audio: AudioMode::System,
        audio_playout: false,
        audio_stats: false,
        update: None::<UpdateConfig>,
        hardware: crate::tpm::key_store(),
        trial: TRIAL.get().is_some(),
    }
}

/// Puts the question to the person at the PC, in Windows' own message with Yes and No, and
/// sends the answer back. No answer in time is a no.
fn ask_person(session_id: Uuid, text: String, answers: mpsc::Sender<(Uuid, bool)>) {
    std::thread::spawn(move || {
        const YES: i32 = 6;
        let (mut title, mut message) = (wide("Remvanta"), wide(&text));
        let mut session = 0u32;
        let mut answer = 0i32;
        // SAFETY: both texts end in zero and their lengths are given in bytes without it;
        // the call waits for the answer, so everything lives long enough.
        let asked = unsafe {
            ProcessIdToSessionId(GetCurrentProcessId(), &mut session);
            WTSSendMessageW(
                null_mut(),
                session,
                title.as_mut_ptr(),
                ((title.len() - 1) * 2) as u32,
                message.as_mut_ptr(),
                ((message.len() - 1) * 2) as u32,
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST,
                50,
                &mut answer,
                1,
            )
        };
        let _ = answers.send((session_id, asked != 0 && answer == YES));
    });
}

/// The worker for files of the person signed in to the session the helper runs in. The helper has none of the
/// system's special rights and could not start one: it leaves the wish for the service, which can.
struct AtTheScreen;

fn own_session() -> u32 {
    let mut session = 0u32;
    // SAFETY: the number is written by the call; on a failure it stays 0, where nobody is signed in.
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    session
}

/// Who is signed in to a session: the domain and the name.
fn person_of(session: u32) -> Option<String> {
    let said = |what| {
        let mut text: *mut u16 = null_mut();
        let mut bytes = 0u32;
        // SAFETY: Windows makes the text, which ends with a zero, and it is freed after it was copied.
        unsafe {
            if WTSQuerySessionInformationW(null_mut(), session, what, &mut text, &mut bytes) == 0 || text.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(text, bytes as usize / 2);
            let copy = String::from_utf16_lossy(units).trim_end_matches('\0').to_owned();
            WTSFreeMemory(text.cast());
            (!copy.is_empty()).then_some(copy)
        }
    };
    Some(format!("{}\\{}", said(WTSDomainName).unwrap_or_default(), said(WTSUserName)?))
}

/// Who has the screen of the session this program runs in.
pub fn front() -> Front {
    let session = own_session();
    let Some(person) = person_of(session) else { return Front::Nobody };
    let own = super::may_ask(&banner::desktop_on_screen());
    if locked(session) {
        return Front::Nobody;
    }
    // Not locked and another desktop: a question for an administrator, or Ctrl+Alt+Del.
    if own { Front::Person(person) } else { Front::Unsure }
}

/// Whether the desktop of the person signed in is in front, unlocked. The desktop's name alone does not say it:
/// the picture of a lock screen may lie over the person's own desktop.
fn own_desk_in_front() -> bool {
    super::may_ask(&banner::desktop_on_screen()) && !locked(own_session())
}

/// Whether Windows says that the session is locked. Not known counts as locked.
fn locked(session: u32) -> bool {
    const UNLOCKED: i32 = 1; // WTS_SESSIONSTATE_UNLOCK
    let mut about: *mut u16 = null_mut();
    let mut bytes = 0u32;
    // SAFETY: Windows makes the answer, whose length is looked at before it is read, and it is freed after.
    unsafe {
        if WTSQuerySessionInformationW(null_mut(), session, WTSSessionInfoEx, &mut about, &mut bytes) == 0 || about.is_null() {
            return true;
        }
        let locked = if bytes as usize >= size_of::<WTSINFOEXW>() {
            let info = about.cast::<WTSINFOEXW>().read_unaligned();
            info.Level != 1 || info.Data.WTSInfoExLevel1.SessionFlags != UNLOCKED
        } else {
            true
        };
        WTSFreeMemory(about.cast());
        locked
    }
}

/// For the app: it only ever sees its own session.
pub fn is_this_user(_person: &str) -> bool {
    true
}

impl remvanta_engine::FilesWorker for AtTheScreen {
    fn front(&self) -> Front {
        front()
    }

    fn start(&self, person: &str) -> Result<remvanta_engine::Running, String> {
        // Asked once more: between the two somebody else may have come to the screen.
        if front() != Front::Person(person.to_owned()) {
            return Err("somebody else has the screen now".into());
        }
        let name = Uuid::new_v4().simple().to_string();
        // For programs with the everyday rights of whoever is signed in, and not for the ones Windows trusts
        // less. That it is the worker is looked at once somebody is there.
        let rule = "D:P(A;;GA;;;SY)(A;;GRGW;;;IU)S:(ML;;NWNR;;;ME)";
        let to = make_pipe(&format!("{name}-in"), rule)?;
        let from = make_pipe(&format!("{name}-out"), rule)?;
        // Dropped, also when something below fails: the service ends that worker.
        let end = EndWish(name.clone());
        wish("start", &name, "")?;
        for pipe in [&to, &from] {
            wait_for_other_end(pipe, Duration::from_secs(10))?;
        }
        let started: u32 = (0..40)
            .find_map(|_| {
                let said = std::fs::read_to_string(wishes().join(format!("runs-{name}"))).ok().and_then(|id| id.parse().ok());
                if said.is_none() {
                    std::thread::sleep(Duration::from_millis(50));
                }
                said
            })
            .ok_or("the service did not say which worker it started")?;
        for pipe in [&to, &from] {
            let mut client = 0u32;
            // SAFETY: the pipe is open and somebody is at its other end.
            let known = unsafe { GetNamedPipeClientProcessId(std::os::windows::io::AsRawHandle::as_raw_handle(pipe), &mut client) } != 0;
            if !known || client != started {
                return Err("another program than the worker was at the pipe".into());
            }
        }
        Ok(remvanta_engine::Running { to: Box::new(to), from: Box::new(from), end: Box::new(move || drop(end)) })
    }
}

/// Tells the service that this worker is no longer wanted.
struct EndWish(String);

impl Drop for EndWish {
    fn drop(&mut self) {
        let _ = wish("end", &self.0, "");
    }
}

/// Where the helper leaves what it wishes from the service, one file for each worker and wish: `start-<name>`
/// and `end-<name>`, and the service's answer `runs-<name>`. Only the system and administrators may open it.
fn wishes() -> PathBuf {
    state_dir().join("service").join("files")
}

/// In one step: the other side never finds half of it.
fn wish(what: &str, name: &str, text: &str) -> Result<(), String> {
    let folder = wishes();
    let draft = folder.join(format!("draft-{what}-{name}"));
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&draft, text))
        .and_then(|()| std::fs::rename(&draft, folder.join(format!("{what}-{name}"))))
        .map_err(|e| format!("{}: {e}", folder.display()))
}

/// The worker's ends of the pipes with this name.
pub fn worker_pipes(name: &str) -> Result<(std::fs::File, std::fs::File), String> {
    let open = |end: &str, write: bool| {
        std::fs::OpenOptions::new().read(!write).write(write).open(pipe_path(&format!("{name}-{end}"))).map_err(|e| e.to_string())
    };
    Ok((open("in", false)?, open("out", true)?))
}

/// The service's part: the worker of the person in this session, started with that person's own everyday
/// rights (for an administrator those without the special ones).
fn start_worker(session: u32, pipes: &str) -> Result<(HANDLE, u32), String> {
    if pipes.len() != 32 || !pipes.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("no name of pipes".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = wide(&super::command_line(&exe, &format!("{} {pipes}", crate::files::WORD)));
    let mut desktop = wide(r"winsta0\default");
    // SAFETY: every pointer is valid for its call, and what is opened here is closed here except the
    // process, which goes to the caller.
    unsafe {
        let mut token: HANDLE = null_mut();
        if WTSQueryUserToken(session, &mut token) == 0 {
            return Err(format!("WTSQueryUserToken {}", GetLastError()));
        }
        let mut variables = null_mut();
        if CreateEnvironmentBlock(&mut variables, token, 0) == 0 {
            let error = GetLastError();
            CloseHandle(token);
            return Err(format!("CreateEnvironmentBlock {error}"));
        }
        let mut startup: STARTUPINFOW = std::mem::zeroed();
        startup.cb = size_of::<STARTUPINFOW>() as u32;
        startup.lpDesktop = desktop.as_mut_ptr();
        let mut made: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessAsUserW(
            token,
            null(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
            variables,
            null(),
            &startup,
            &mut made,
        );
        let error = GetLastError();
        DestroyEnvironmentBlock(variables);
        CloseHandle(token);
        if ok == 0 {
            return Err(format!("CreateProcessAsUserW {error}"));
        }
        CloseHandle(made.hThread);
        Ok((made.hProcess, made.dwProcessId))
    }
}

/// A worker for files that the service started.
struct FilesProcess {
    process: HANDLE,
    /// Set when it is to end: it gets a moment to remove what is not complete.
    until: Option<Instant>,
}

impl FilesProcess {
    fn runs(&self) -> bool {
        // SAFETY: the process was opened by its start and is not closed yet.
        unsafe { WaitForSingleObject(self.process, 0) == WAIT_TIMEOUT }
    }
}

impl Drop for FilesProcess {
    fn drop(&mut self) {
        // SAFETY: as above. One that ended is not ended again.
        unsafe {
            TerminateProcess(self.process, 1);
            CloseHandle(self.process);
        }
    }
}

type Workers = std::collections::HashMap<String, FilesProcess>;

/// Carries out what the helper wished for. Without a helper nobody uses the workers.
fn take_files_wishes(session: Option<u32>, workers: &mut Workers) {
    let soon = || Some(Instant::now() + Duration::from_secs(3));
    if session.is_none() {
        for worker in workers.values_mut().filter(|worker| worker.until.is_none()) {
            worker.until = soon();
        }
    }
    let mut found: Vec<String> =
        std::fs::read_dir(wishes()).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
    // "end" before "start": a worker that is wished for and given up at once is not started.
    found.sort();
    for file in &found {
        let Some((what, name)) = file.split_once('-').filter(|(what, _)| matches!(*what, "start" | "end")) else { continue };
        let _ = std::fs::remove_file(wishes().join(file));
        if what == "end" {
            let _ = std::fs::remove_file(wishes().join(format!("runs-{name}")));
            if let Some(worker) = workers.get_mut(name) {
                worker.until = worker.until.or_else(soon);
            }
            continue;
        }
        let Some(session) = session.filter(|_| workers.len() < 4 && !found.contains(&format!("end-{name}"))) else { continue };
        match start_worker(session, name) {
            Ok((process, id)) => {
                workers.insert(name.to_owned(), FilesProcess { process, until: None });
                let _ = wish("runs", name, &id.to_string());
            }
            Err(error) => remvanta_engine::note(&format!("service: no worker for files: {error}")),
        }
    }
    workers.retain(|_, worker| worker.runs() && worker.until.is_none_or(|until| Instant::now() < until));
}

/// Where received files go, when the folder is Windows' own: a folder an ordinary user
/// made or turned into a link is not written to by the system. No folder, no files.
fn received_files() -> Option<PathBuf> {
    if TRIAL.get().is_some() {
        return None;
    }
    let folder = super::received_files_dir(&folder_from("PUBLIC", r"C:\Users\Public"));
    match folder_trusted(&folder) {
        Ok(()) => Some(folder),
        Err(why) => {
            remvanta_engine::note(&format!("helper: no files are taken, {why}"));
            None
        }
    }
}

/// What the helper needs from Windows.
struct Desk {
    banner: Banner,
}

impl host::Seat for Desk {
    fn banner(&self, text: Option<String>) {
        self.banner.show(text);
    }

    fn banner_clicked(&self) -> bool {
        self.banner.clicked()
    }

    fn banner_unseen(&self) -> bool {
        self.banner.unseen()
    }

    fn own_desk(&self) -> bool {
        own_desk_in_front()
    }

    fn ask(&self, session_id: Uuid, text: String, answers: mpsc::Sender<(Uuid, bool)>) {
        ask_person(session_id, text, answers);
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
    remvanta_engine::on_secure_attention(ask_for_sas);
    remvanta_engine::on_lock(lock_screen);
    // The clipboard is the signed-in person's. At the lock and sign-in screens it stays shut:
    // whoever connects then has not shown that they are that person.
    remvanta_engine::set_clipboard_gate(own_desk_in_front);
    let places = host::Places { folder: folder.clone(), busy: busy_note(), status: status_file(), version: VERSION };
    host::run(config(folder), places, &Desk { banner: Banner::start() })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testfolder::TestFolder;

    #[test]
    fn a_program_that_cannot_be_put_in_place_leaves_the_old_one() {
        let folder = TestFolder::new("place");
        let [own, next, target, old] = ["own.exe", "remvanta.setup.exe", "remvanta.exe", "remvanta.old.exe"].map(|name| folder.join(name));
        let text = |file: &Path| std::fs::read_to_string(file).ok();
        std::fs::write(&own, "new").unwrap();
        own_copy(&own, &next).unwrap();
        put_in_place(&next, &target, &old).unwrap();
        assert_eq!((text(&target).as_deref(), text(&old), text(&next)), (Some("new"), None, None), "there was none before");
        std::fs::write(&target, "old").unwrap();
        assert!(put_in_place(&next, &target, &old).is_err(), "nothing was prepared");
        assert_eq!(text(&target).as_deref(), Some("old"));
        own_copy(&own, &next).unwrap();
        put_in_place(&next, &target, &old).unwrap();
        assert_eq!((text(&target).as_deref(), text(&old).as_deref()), (Some("new"), Some("old")));
    }

    #[test]
    fn direct_connections_are_answered_with_a_no() {
        assert_eq!(carry(Word::Direct), Err(super::super::DIRECT_GONE.into()));
    }

    /// Needs an administrator's rights, as the program at the other end has them.
    #[test]
    fn the_two_ends_of_the_private_pipe_hear_each_other() {
        if tool("net.exe", &["session"]).is_err() {
            println!("not an administrator: the pipe is not tried");
            return;
        }
        let name = remvanta_engine::Uuid::new_v4().simple().to_string();
        let pipe = make_talk(&name).unwrap();
        assert!(make_talk(&name).is_err(), "nobody else can make the same one");
        let other = std::thread::spawn({
            let name = name.clone();
            move || {
                let mut talk = open_talk(&name).unwrap();
                talk.say(&json!({"ok": true, "event": null})).unwrap();
                let heard = talk.hear().unwrap();
                talk.say(&json!({"ok": true, "event": heard["cmd"]})).unwrap();
                assert!(talk.hear().is_none(), "the app is gone");
            }
        });
        let mut talk = joined(pipe).unwrap();
        talk.answer().unwrap();
        talk.say(&json!({"cmd": "state"})).unwrap();
        assert_eq!(talk.answer().unwrap(), "state");
        assert!(open_talk(&name).is_err(), "a second program is not let in");
        drop(talk);
        other.join().unwrap();
        // Most words are answered and then that program ends, perhaps before this one looks.
        let pipe = make_talk(&name).unwrap();
        open_talk(&name).unwrap().say(&json!({"ok": false, "error": "no"})).unwrap();
        assert_eq!(joined(pipe).unwrap().answer(), Err("no".into()));
    }
}
