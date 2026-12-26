//! The worker that does the work with files (`remvanta_engine::Worker`): this same program, started once more with
//! one word, as the person whose files they are. It knows nothing but its two pipes and the disk.
//!
//! Here is the worker's own start, and how the app gets one: the app is the person already. How the
//! system service gets one is in `service/{linux,win}.rs`.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};

use remvanta_engine::{FilesWorker, Running};

/// The first word that makes this program a worker.
pub const WORD: &str = "files-worker";

/// Runs when the program was started as a worker, and then ends the program. On Windows the
/// service names the pipes; everywhere else they are the worker's own input and output.
pub fn run_if_asked() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [WORD] => {
            serve(std::io::stdin(), std::io::stdout());
            std::process::exit(0);
        }
        #[cfg(windows)]
        [WORD, pipes] => {
            let ends = crate::service::system::worker_pipes(pipes);
            let failed = ends.map(|(from, to)| serve(from, to)).is_err();
            std::process::exit(i32::from(failed));
        }
        _ => {}
    }
}

fn serve(from: impl Read + Send + 'static, to: impl Write + Send + 'static) {
    remvanta_engine::serve_files(from, to);
}

/// The two ends and the end of a worker that was started as a child of this program.
pub fn running(mut child: Child) -> Result<Running, String> {
    let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return Err("the worker has no pipes".into());
    };
    let end = move || {
        // It ended by itself, unless a disk does not answer it.
        let _ = child.kill();
        let _ = child.wait();
    };
    Ok(Running { to: Box::new(to), from: Box::new(from), end: Box::new(end) })
}

/// The worker of the app.
pub struct Own;

impl FilesWorker for Own {
    fn who(&self) -> Option<String> {
        // A test in a container or on a drawn screen has no login service to ask.
        if crate::hooks::dev_option("FILES_ALWAYS").is_some() {
            return Some("test".into());
        }
        unlocked().then(|| "app".to_owned())
    }

    fn start(&self) -> Result<Running, String> {
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut command = Command::new(program);
        command.arg(WORD).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        running(command.spawn().map_err(|e| e.to_string())?)
    }
}

/// Whether this person's own desktop is in front and unlocked. Whoever connects while it is locked
/// has not shown that they are this person. Not known means no.
fn unlocked() -> bool {
    #[cfg(target_os = "macos")]
    return crate::mac::unlocked();
    #[cfg(any(windows, target_os = "linux"))]
    return crate::service::system::own_desk_in_front();
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    false
}
