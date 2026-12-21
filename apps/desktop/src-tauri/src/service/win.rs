//! The Windows side of the system service: what needs Windows itself. The decisions are in
//! `service.rs`; this file carries them out.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command as Program;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use remvanta_engine::{AudioMode, ClipboardMode, Command, Config, Engine, Event, InputMode, UpdateConfig, Uuid};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_CALL_NOT_IMPLEMENTED, GetLastError, HANDLE, LocalFree, NO_ERROR, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, SecurityImpersonation, SetTokenInformation, TokenPrimary, TokenSessionId,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId, WTSSendMessageW};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SESSIONCHANGE, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE,
    SERVICE_CONTROL_SESSIONCHANGE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS,
    SERVICE_STATUS_HANDLE, SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
    StartServiceCtrlDispatcherW,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateEventW, CreateProcessAsUserW, GetCurrentProcess, GetCurrentProcessId, OpenEventW, OpenProcessToken,
    PROCESS_INFORMATION, STARTUPINFOW, SetEvent, TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_DEFBUTTON2, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO};

use super::banner::{self, Banner};
use super::{Step, Word};
use crate::paths::DEV;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn folder_from(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(fallback))
}

fn state_dir() -> PathBuf {
    super::machine_state_dir(&folder_from("ProgramData", r"C:\ProgramData"), DEV)
}

fn installed_exe() -> PathBuf {
    super::service_exe(&folder_from("ProgramW6432", r"C:\Program Files"), DEV)
}

fn system_tool(name: &str) -> PathBuf {
    folder_from("SystemRoot", r"C:\Windows").join("System32").join(name)
}

/// Runs the role and gives the process's exit code.
pub fn run(word: Word) -> i32 {
    match word {
        Word::App => 0,
        // Neither role goes on with a folder somebody else may have prepared.
        Word::Service | Word::Helper if folder_trusted(&state_dir()).is_err() => 1,
        Word::Service => service(),
        Word::Helper => helper(),
        Word::Install => told(install()),
        Word::Uninstall => told(uninstall()),
        Word::Join { line, name } => told(join(&line, name.as_deref(), asks())),
        Word::Unattended(on) => told(set_unattended(on)),
        Word::Setup { line, name } => told(install().and_then(|installed| match line {
            Some(line) => join(&line, name.as_deref(), asks()).map(|added| format!("{installed}\n{added}")),
            None => Ok(installed),
        })),
        Word::Wrong(text) => told(Err(text.into())),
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

/// What the service says about itself, for the app. None when it has not said anything.
pub fn read_status() -> Option<super::Status> {
    serde_json::from_slice(&std::fs::read(status_file()).ok()?).ok()
}

/// Starts one of the administrator's commands with the service's own program, which only
/// administrators can change. Windows asks for an administrator.
pub fn elevate(arguments: &str) -> Result<(), String> {
    let (verb, program, arguments) = (wide("runas"), wide(&installed_exe().to_string_lossy()), wide(arguments));
    // SAFETY: every text ends in zero and lives through the call.
    let result = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), program.as_ptr(), arguments.as_ptr(), null(), 0) };
    if result as usize > 32 { Ok(()) } else { Err("Windows did not start it. An administrator must agree.".into()) }
}

/// Lets the service take over a PC the app has added: starts the setup step as an
/// administrator, from this very program, with the line the server gave for it.
pub fn take_over(line: &str, unattended: bool) -> Result<(), String> {
    let arguments = super::take_over_arguments(line, unattended).ok_or("The server's line could not be used.")?;
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let (verb, program, arguments) = (wide("runas"), wide(&own.to_string_lossy()), wide(&arguments));
    // SAFETY: every text ends in zero and lives through the call.
    let result = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), program.as_ptr(), arguments.as_ptr(), null(), 0) };
    if result as usize > 32 { Ok(()) } else { Err("Windows did not start the setup. An administrator must agree.".into()) }
}

/// The administrator's switch for "connect when nobody is here". The helper holds the
/// PC's identity, so the wish is left for it, as with adding the PC.
fn set_unattended(on: bool) -> Result<String, String> {
    if !service_exists() {
        return Err("Install the service first: remvanta service-install".into());
    }
    let wish = state_dir().join("set.json");
    std::fs::write(&wish, serde_json::json!({ "unattended": on }).to_string())
        .map_err(|e| format!("{}: {e} (run this as an administrator)", wish.display()))?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(15) {
        if !wish.exists() {
            return Ok(if on {
                "People in this PC's group can connect when nobody is here.".into()
            } else {
                "Nobody connects to this PC without a yes from a person signed in here.".into()
            });
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = std::fs::remove_file(&wish);
    Err("The service did not answer.".into())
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
    for _ in 0..40 {
        match tool("sc.exe", &["query", name]) {
            Ok(text) if !text.contains("STOPPED") => std::thread::sleep(Duration::from_millis(250)),
            _ => break,
        }
    }
}

fn install() -> Result<String, String> {
    let name = super::service_name(DEV);
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = installed_exe();
    if service_exists() {
        stop_service();
    }
    if own != target {
        let folder = target.parent().ok_or("no folder for the service")?;
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e} (run this as an administrator)", folder.display()))?;
        // The copy that just stopped may hold its file for a moment longer.
        let mut tries = 0;
        while let Err(error) = std::fs::copy(&own, &target) {
            tries += 1;
            if tries > 40 {
                return Err(format!("{}: {error} (run this as an administrator)", target.display()));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    let state = make_state_dir()?;
    make_status_dir()?;
    allow_sas(&state)?;
    let command = super::command_line(&target, "service");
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
    tool("sc.exe", &["start", name])?;
    Ok(format!("{} is installed and running.", super::display_name(DEV)))
}

fn uninstall() -> Result<String, String> {
    let name = super::service_name(DEV);
    if service_exists() {
        stop_service();
        tool("sc.exe", &["delete", name])?;
    }
    restore_sas(&state_dir());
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

fn join(line: &str, name: Option<&str>, ask: bool) -> Result<String, String> {
    if !service_exists() {
        return Err("Install the service first: remvanta service-install".into());
    }
    let folder = state_dir();
    let (request, answer) = (folder.join("join.json"), folder.join("join-result.json"));
    let _ = std::fs::remove_file(&answer);
    let text = serde_json::json!({ "line": line, "name": name.unwrap_or_default(), "unattended": !ask }).to_string();
    std::fs::write(&request, text).map_err(|e| format!("{}: {e} (run this as an administrator)", request.display()))?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) {
        if let Ok(text) = std::fs::read_to_string(&answer) {
            let _ = std::fs::remove_file(&answer);
            let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            return match value["ok"].as_bool() {
                Some(true) => Ok(format!("This PC is added as \"{}\".", value["name"].as_str().unwrap_or_default())),
                _ => Err(value["error"].as_str().unwrap_or("The PC could not be added.").to_string()),
            };
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    let _ = std::fs::remove_file(&request);
    Err("The service did not answer. Is someone's session, or the sign-in screen, on this PC's screen?".into())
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

// ---------------------------------------------------------------- the service's own updates

/// Set when a new version is in place: the service stops its helper and ends without
/// saying "stopped", so Windows starts it again, as the new version.
static RESTART: AtomicBool = AtomicBool::new(false);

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

/// Looks for a newer version, takes the program out of its signed installer and puts it in
/// place of this one. Gives the version when that happened.
fn update_once() -> Result<Option<String>, String> {
    let folder = state_dir().join("service");
    let Some(config) = update_config(&folder) else { return Ok(None) };
    let taken = folder.join("updated-to");
    let before = std::fs::read_to_string(&taken).ok();
    let wanted = |offered: &str| super::worth_taking(offered, before.as_deref());
    let Some((version, installer)) =
        remvanta_engine::update::fetch(&config, env!("CARGO_PKG_VERSION"), wanted).map_err(|e| format!("{e:#}"))?
    else {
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
        return Err(format!("the installer of {version} gave no program ({status})"));
    }
    // The signature covers the file, not the number the feed gave it: the program says itself
    // which version it is.
    super::swap_allowed(&version, file_version(&new).as_deref(), env!("CARGO_PKG_VERSION"))?;
    // Someone may have connected during the download. The next look takes it.
    if busy_note().exists() {
        return Ok(None);
    }
    // A running program cannot be overwritten, but it can be renamed. The new one is copied
    // next to it first, so that no moment has no program at all for longer than two renames.
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = own.with_extension("old.exe");
    let next = own.with_extension("new.exe");
    let _ = std::fs::remove_file(&old);
    std::fs::copy(&new, &next).map_err(|e| format!("copy the new program: {e}"))?;
    std::fs::rename(&own, &old).map_err(|e| format!("move the old program away: {e}"))?;
    if let Err(error) = std::fs::rename(&next, &own) {
        let _ = std::fs::rename(&old, &own);
        return Err(format!("put the new program in place: {error}"));
    }
    let _ = std::fs::write(&taken, &version);
    let _ = std::fs::remove_dir_all(&work);
    Ok(Some(version))
}

fn serve_updates() {
    std::thread::spawn(|| {
        let mut looked: Option<Instant> = None;
        loop {
            if super::update_now(busy_note().exists(), looked.map(|at| at.elapsed())) {
                looked = Some(Instant::now());
                match update_once() {
                    Ok(Some(version)) => {
                        remvanta_engine::note(&format!("service: version {version} is in place, starting again as it"));
                        RESTART.store(true, Ordering::SeqCst);
                        WAKE.1.notify_all();
                        return;
                    }
                    Ok(None) => {}
                    Err(error) => remvanta_engine::note(&format!("service: the update was not installed: {error}")),
                }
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
    let mut command = wide(&super::command_line(&exe, "helper"));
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
    remvanta_engine::note(&format!("service: {} started", env!("CARGO_PKG_VERSION")));
    report(SERVICE_RUNNING);
    serve_sas();
    // What an update left behind: the program this one replaced.
    if let Ok(own) = std::env::current_exe() {
        let _ = std::fs::remove_file(own.with_extension("old.exe"));
    }
    serve_updates();

    let mut helper: Option<Helper> = None;
    let mut failures = 0u32;
    let mut not_before = Instant::now();
    while !STOP.load(Ordering::SeqCst) {
        if RESTART.load(Ordering::SeqCst) {
            if let Some(helper) = helper.take() {
                helper.stop();
            }
            // No "stopped" is reported: to Windows the service failed, and it starts it again.
            std::process::exit(1);
        }
        if let Some(ended) = helper.take_if(|helper| !helper.alive()) {
            // A helper that ended within seconds could not run: the next one waits longer.
            failures = if ended.started.elapsed() < Duration::from_secs(20) { failures + 1 } else { 0 };
            not_before = Instant::now() + super::wait_before_start(failures);
            remvanta_engine::note(&format!("service: the helper in session {} ended", ended.session));
        }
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
        let guard = WAKE.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = WAKE.1.wait_timeout(guard, Duration::from_secs(1));
    }
    if let Some(helper) = helper.take() {
        helper.stop();
    }
    remvanta_engine::note("service: stopped");
    report(SERVICE_STOPPED);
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
        app_version: env!("CARGO_PKG_VERSION").into(),
        computer_name: gethostname::gethostname().to_string_lossy().into_owned(),
        can_host: true,
        input: InputMode::System,
        // The clipboard belongs to the session the helper runs in, so it is the one of the
        // person signed in there. A file sent here goes to the Downloads every user shares.
        // Both only when the group's rules grant them, as for the app.
        clipboard: ClipboardMode::System,
        files_dir: received_files(),
        test_pattern: false,
        fail_capture: false,
        audio: AudioMode::System,
        audio_playout: false,
        audio_stats: false,
        update: None::<UpdateConfig>,
        hardware: crate::tpm::key_store(),
    }
}

/// A request an administrator left in the computer's folder, carried out once.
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

fn take_wish(folder: &Path, engine: &Engine) {
    let wish = folder.join("set.json");
    let Ok(text) = std::fs::read_to_string(&wish) else { return };
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if let Some(enabled) = value["unattended"].as_bool() {
        remvanta_engine::note(if enabled {
            "helper: an administrator turned on connections with nobody here"
        } else {
            "helper: an administrator turned off connections with nobody here"
        });
        engine.send(Command::SetUnattended { enabled });
    }
    let _ = std::fs::remove_file(&wish);
}

fn tell_status(status: &super::Status, told: &mut Option<super::Status>) {
    if told.as_ref() == Some(status) {
        return;
    }
    let file = status_file();
    let draft = file.with_extension("new");
    if std::fs::write(&draft, serde_json::to_vec(status).unwrap_or_default()).is_ok() && std::fs::rename(&draft, &file).is_ok() {
        *told = Some(status.clone());
    }
}

/// Where received files go, when the folder is Windows' own: a folder an ordinary user
/// made or turned into a link is not written to by the system. No folder, no files.
fn received_files() -> Option<PathBuf> {
    let folder = super::received_files_dir(&folder_from("PUBLIC", r"C:\Users\Public"));
    match folder_trusted(&folder) {
        Ok(()) => Some(folder),
        Err(why) => {
            remvanta_engine::note(&format!("helper: no files are taken, {why}"));
            None
        }
    }
}

fn take_join(folder: &Path, engine: &Engine, waiting: &mut Option<Instant>) {
    let request = folder.join("join.json");
    let Ok(text) = std::fs::read_to_string(&request) else { return };
    let _ = std::fs::remove_file(&request);
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let (Some(line), name) = (value["line"].as_str(), value["name"].as_str().unwrap_or_default()) else { return };
    engine.send(Command::Join { line: line.into(), name: name.into(), unattended: value["unattended"].as_bool().unwrap_or(true) });
    *waiting = Some(Instant::now());
}

fn answer_join(folder: &Path, value: serde_json::Value) {
    let _ = std::fs::write(folder.join("join-result.json"), value.to_string());
}

fn helper() -> i32 {
    let folder = state_dir();
    let (events, received) = mpsc::channel::<Event>();
    let engine = match Engine::start(config(folder.clone()), move |event| drop(events.send(event)), None) {
        Ok(engine) => engine,
        Err(_) => return 1,
    };
    let _ = std::fs::remove_file(busy_note());
    remvanta_engine::on_secure_attention(ask_for_sas);
    // The clipboard is the signed-in person's. At the lock and sign-in screens it stays shut:
    // whoever connects then has not shown that they are that person.
    remvanta_engine::set_clipboard_gate(|| super::may_ask(&banner::desktop_on_screen()));
    remvanta_engine::note("helper: started");
    // Set while an administrator's `service-join` waits for its answer.
    let mut joining: Option<Instant> = None;
    // Who is connected now, in the order they came: the banner names them.
    let banner = Banner::start();
    let mut connected = Vec::new();
    // What the app on this PC is told, and the answers of the person who was asked.
    let mut status = super::Status { version: env!("CARGO_PKG_VERSION").into(), ..Default::default() };
    let mut told = None;
    let (answers, answered) = mpsc::channel::<(Uuid, bool)>();
    let mut asked: Vec<(Uuid, Vec<String>)> = Vec::new();
    loop {
        take_join(&folder, &engine, &mut joining);
        take_wish(&folder, &engine);
        tell_status(&status, &mut told);
        while let Ok((session_id, approve)) = answered.try_recv() {
            if let Some(at) = asked.iter().position(|(id, _)| *id == session_id) {
                let (_, capabilities) = asked.remove(at);
                remvanta_engine::note(if approve { "helper: the person here said yes" } else { "helper: the person here did not say yes" });
                // A yes covers what the question named, nothing else.
                engine.send(Command::Decide {
                    session_id,
                    approve,
                    capabilities: if approve { super::asked_capabilities(&capabilities) } else { Vec::new() },
                });
            }
        }
        // A click on the banner is a person at this PC ending it.
        if banner.clicked() {
            remvanta_engine::note("helper: the banner was clicked, the sessions are ended");
            for (session_id, _) in &connected {
                engine.send(Command::End { session_id: *session_id });
            }
        }
        match received.recv_timeout(Duration::from_millis(200)) {
            Ok(Event::Session { session_id, role, state, peer_name, .. }) if role == "host" => {
                connected.retain(|(id, _)| *id != session_id);
                if state != "ended" {
                    connected.push((session_id, peer_name));
                }
                // The service puts no new version in place while this note is there.
                if connected.is_empty() {
                    let _ = std::fs::remove_file(busy_note());
                } else {
                    let _ = std::fs::write(busy_note(), "");
                }
                let names: Vec<String> = connected.iter().map(|(_, name)| name.clone()).collect();
                banner.show(super::banner_text(&names));
                status.connected = names;
            }
            // A request that needs a yes is put to a person signed in at their own desktop.
            // At the lock or sign-in screen nobody can be asked, and it is refused. A session
            // with nobody asked never becomes this event.
            Ok(Event::SessionRequested { session_id, user_name, controller_name, capabilities, .. }) => {
                if super::may_ask(&banner::desktop_on_screen()) {
                    remvanta_engine::note("helper: a request that needs a yes is put to the person here");
                    asked.push((session_id, capabilities.clone()));
                    ask_person(session_id, super::question_text(&user_name, &controller_name, &capabilities), answers.clone());
                } else {
                    remvanta_engine::note("helper: a request that needs a person was refused, nobody can be asked here");
                    engine.send(Command::Decide { session_id, approve: super::ANSWER_WHEN_ASKED, capabilities: Vec::new() });
                }
            }
            Ok(Event::State {
                server, organization, enrolled, device_name, verification_code, online, unattended, key_protection, ..
            }) => {
                if joining.is_some() && enrolled && unattended {
                    joining = None;
                    answer_join(&folder, serde_json::json!({ "ok": true, "name": device_name }));
                }
                status = super::Status {
                    enrolled,
                    name: device_name,
                    server,
                    organization,
                    online,
                    unattended,
                    verification_code,
                    key_protection,
                    ..status
                };
            }
            Ok(Event::Error { message, .. }) if joining.is_some() => {
                joining = None;
                answer_join(&folder, serde_json::json!({ "ok": false, "error": message }));
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return 1,
        }
        if joining.is_some_and(|since| since.elapsed() > Duration::from_secs(45)) {
            joining = None;
            answer_join(&folder, serde_json::json!({ "ok": false, "error": "The server did not answer in time." }));
        }
    }
}
