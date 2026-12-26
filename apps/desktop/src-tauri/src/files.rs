//! The worker that does the work with files (`remvanta_engine::Worker`): this same program, started once more with
//! one word, as the person whose files they are. It knows nothing but its two pipes and the disk.
//!
//! Here is the worker's own start, and how the app gets one: the app is the person already. How the
//! system service gets one is in `service/{linux,win}.rs`.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use remvanta_engine::{FilesWorker, Front, Running};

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

/// Workers that were ended and are still there.
fn stuck() -> MutexGuard<'static, Vec<Child>> {
    static STUCK: Mutex<Vec<Child>> = Mutex::new(Vec::new());
    STUCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether another worker may be started: not beside many that cannot be ended.
pub fn room() -> Result<(), String> {
    let mut stuck = stuck();
    stuck.retain_mut(|child| matches!(child.try_wait(), Ok(None)));
    if stuck.len() < 4 { Ok(()) } else { Err("too many workers hang in a disk that does not answer".into()) }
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
        let until = Instant::now() + Duration::from_secs(2);
        while matches!(child.try_wait(), Ok(None)) {
            if Instant::now() > until {
                // It hangs in a disk that does not answer, and nothing can end it before that does.
                stuck().push(child);
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    Ok(Running { to: Box::new(to), from: Box::new(from), end: Box::new(end) })
}

/// The worker of the app.
pub struct Own;

impl FilesWorker for Own {
    /// Always the same person here: the question is only whether they have the screen, unlocked.
    fn front(&self) -> Front {
        #[cfg(target_os = "macos")]
        return if crate::mac::unlocked() { Front::Person("own".into()) } else { Front::Nobody };
        #[cfg(any(windows, target_os = "linux"))]
        return match crate::service::system::front() {
            Front::Person(person) if crate::service::system::is_this_user(&person) => Front::Person(person),
            Front::Unsure => Front::Unsure,
            _ => Front::Nobody,
        };
        #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
        Front::Nobody
    }

    fn start(&self, _person: &str) -> Result<Running, String> {
        room()?;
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
