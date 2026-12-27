//! The app's own log file, for finding out afterwards why something did not work.
//!
//! One text file in the state folder, `logs/remvanta.log`, with the two files before it
//! kept as `.1` and `.2`. It says what happened and why: never a token, a key, a password,
//! clipboard text, a file name, a typed key or the contents of a message. Writing it can
//! never stop the app: when the folder cannot be written, logging does nothing.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A file is closed and a new one begun when it reaches this size.
const LIMIT: u64 = 1024 * 1024;
const NAME: &str = "remvanta.log";
/// A line's text is cut at this many characters. Some of it comes from other computers.
const LINE_LIMIT: usize = 500;

struct Open {
    file: File,
    path: PathBuf,
    size: u64,
}

/// One log file and the two before it.
pub struct Log(Mutex<Option<Open>>);

impl Log {
    /// Opens the log in `state_dir/logs`, adding to what is there. Never fails: a log that
    /// cannot be opened takes lines and drops them.
    pub fn open(state_dir: &Path) -> Log {
        Log(Mutex::new(open(&state_dir.join("logs").join(NAME))))
    }

    /// Where the lines go, for "Show log file". None when nothing is being written.
    pub fn path(&self) -> Option<PathBuf> {
        self.0.lock().ok()?.as_ref().map(|open| open.path.clone())
    }

    /// Writes one line with the time in front. Control characters in the text become spaces
    /// and a long text is cut, so that text from somewhere else cannot pose as a line of its
    /// own, change a terminal's colours or fill the file.
    pub fn line(&self, text: &str) {
        let Ok(mut slot) = self.0.lock() else { return };
        let Some(open) = slot.as_mut() else { return };
        let time = time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default();
        let line = format!("{time} {}\n", clean(text));
        if open.file.write_all(line.as_bytes()).is_err() {
            // The disk is full or the file is gone: stop, quietly.
            *slot = None;
            return;
        }
        open.size += line.len() as u64;
        if open.size >= LIMIT {
            let path = open.path.clone();
            *slot = None; // closes the file, which Windows needs before a rename
            let _ = fs::rename(numbered(&path, 1), numbered(&path, 2));
            let _ = fs::rename(&path, numbered(&path, 1));
            *slot = self::open(&path);
        }
    }
}

fn clean(text: &str) -> String {
    text.chars().take(LINE_LIMIT).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

fn numbered(path: &Path, n: u8) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{n}"));
    name.into()
}

fn open(path: &Path) -> Option<Open> {
    fs::create_dir_all(path.parent()?).ok()?;
    let file = OpenOptions::new().create(true).append(true).open(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    Some(Open { file, path: path.to_owned(), size })
}

/// The log of the engine that runs in this process. An app starts one engine; a test may
/// start several, and then the last one's folder gets the lines.
static CURRENT: Mutex<Option<Arc<Log>>> = Mutex::new(None);

/// Starts logging into `state_dir`, and sends panics there too.
pub fn init(state_dir: &Path) {
    if let Ok(mut current) = CURRENT.lock() {
        *current = Some(Arc::new(Log::open(state_dir)));
    }
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
            let what =
                info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned());
            write(format_args!("panic at {place}: {}", what.unwrap_or_default()));
            before(info);
        }));
    });
}

/// Where the current log is written, or None.
pub fn path() -> Option<PathBuf> {
    CURRENT.lock().ok()?.as_ref()?.path()
}

/// Writes a line to the log and to standard error. Use the `log!` macro.
pub fn write(text: std::fmt::Arguments) {
    let text = clean(&text.to_string());
    // Not eprintln!: it panics when standard error is closed, and this runs in the panic hook.
    let _ = writeln!(std::io::stderr(), "remvanta: {text}");
    let log = CURRENT.lock().ok().and_then(|current| current.clone());
    if let Some(log) = log {
        log.line(&text);
    }
}

/// Writes one line to the log file and to standard error, with `format!`'s arguments.
/// Never put a secret, a message's contents or anything a person typed in it.
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(format_args!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testfolder::TestFolder;

    /// The second is a place in the first that is not there yet.
    fn folder(name: &str) -> (TestFolder, PathBuf) {
        let folder = TestFolder::new(name);
        let dir = folder.join("state");
        (folder, dir)
    }

    #[test]
    fn a_line_is_written_with_its_time() {
        let (_folder, dir) = folder("line");
        let log = Log::open(&dir);
        log.line("capture started");
        let text = fs::read_to_string(dir.join("logs/remvanta.log")).unwrap();
        let (time, rest) = text.trim_end().split_once(' ').unwrap();
        assert_eq!(rest, "capture started");
        assert!(time::OffsetDateTime::parse(time, &time::format_description::well_known::Rfc3339).is_ok(), "{time}");
        assert_eq!(log.path(), Some(dir.join("logs/remvanta.log")));
    }

    #[test]
    fn a_line_break_inside_a_line_does_not_make_a_second_line() {
        let (_folder, dir) = folder("breaks");
        let log = Log::open(&dir);
        log.line("first\nforged line\r\nmore");
        assert_eq!(fs::read_to_string(dir.join("logs/remvanta.log")).unwrap().lines().count(), 1);
    }

    #[test]
    fn control_characters_are_taken_out_and_a_long_line_is_cut() {
        let (_folder, dir) = folder("clean");
        let log = Log::open(&dir);
        log.line(&format!("name \u{1b}[31mred\u{7}\t{}", "y".repeat(5000)));
        let text = fs::read_to_string(dir.join("logs/remvanta.log")).unwrap();
        let rest = text.trim_end().split_once(' ').unwrap().1;
        assert!(rest.starts_with("name  [31mred  yyy"), "{}", &rest[..30]);
        assert!(!rest.chars().any(char::is_control));
        assert_eq!(rest.chars().count(), LINE_LIMIT);
    }

    #[test]
    fn the_file_starts_again_at_the_limit_and_three_are_kept() {
        let (_folder, dir) = folder("rotate");
        let log = Log::open(&dir);
        let line = "x".repeat(400);
        // About 3.5 files' worth.
        for _ in 0..(LIMIT as usize * 7 / 2 / 430) {
            log.line(&line);
        }
        let mut names: Vec<String> =
            fs::read_dir(dir.join("logs")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["remvanta.log", "remvanta.log.1", "remvanta.log.2"]);
        for name in names {
            assert!(fs::metadata(dir.join("logs").join(name)).unwrap().len() <= LIMIT + 1100);
        }
    }

    #[test]
    fn an_existing_log_is_added_to() {
        let (_folder, dir) = folder("again");
        Log::open(&dir).line("one");
        Log::open(&dir).line("two");
        assert_eq!(fs::read_to_string(dir.join("logs/remvanta.log")).unwrap().lines().count(), 2);
    }

    #[test]
    fn a_folder_that_cannot_be_written_stops_logging_and_nothing_else() {
        let (_folder, dir) = folder("blocked");
        // A file where the folder should be: nothing can be made inside it.
        fs::write(&dir, b"in the way").unwrap();
        let log = Log::open(&dir);
        log.line("nobody reads this");
        assert_eq!(log.path(), None);
    }

    #[test]
    fn two_threads_write_whole_lines() {
        let (_folder, dir) = folder("threads");
        let log = std::sync::Arc::new(Log::open(&dir));
        let threads: Vec<_> = (0..2)
            .map(|n| {
                let log = log.clone();
                std::thread::spawn(move || {
                    for i in 0..1000 {
                        log.line(&format!("thread {n} line {i} end"));
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let text = fs::read_to_string(dir.join("logs/remvanta.log")).unwrap();
        assert_eq!(text.lines().count(), 2000);
        assert!(text.lines().all(|l| l.ends_with(" end")));
    }
}
