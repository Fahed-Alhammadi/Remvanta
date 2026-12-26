//! The disk of this computer as the person signed in at its screen may use it, for a session that
//! was granted `browse`. See `contracts/control.md`, "Browsing".
//!
//! The service runs with the highest rights of the computer, so it must never touch a path that
//! came from far with them: a link could lead anywhere. Every look at the disk happens on a thread of its
//! own that first becomes that person (`Person`), and ends after it. The system then decides what may be opened.

use std::{
    fs::{File, OpenOptions},
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::UNIX_EPOCH,
};

use serde::{Deserialize, Serialize};

/// The most entries one look at a folder gives.
pub const MOST_ENTRIES: usize = 10_000;
/// Entries in one message, which must stay under what a data channel takes.
pub const PER_MESSAGE: usize = 200;
/// The longest path that is looked at, in bytes.
pub const LONGEST_PATH: usize = 4096;

/// Whose files they are, on a computer that a service with more rights shares.
pub trait AsPerson: Send + Sync {
    /// Whether that person's own desktop is in front and unlocked.
    fn here(&self) -> bool;
    /// Gives this thread the rights of that person, for good, and says where their own folder is. The
    /// thread does nothing afterwards but what it was made for.
    fn become_person(&self) -> Result<PathBuf, &'static str>;
}

/// None in the config: this program runs as the person already.
#[derive(Clone)]
pub struct Person(pub Arc<dyn AsPerson>);

impl std::fmt::Debug for Person {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Person")
    }
}

pub fn here(person: Option<&Person>) -> bool {
    person.is_none_or(|person| person.0.here())
}

/// Does `work` as the person, on a thread of its own, and hands the result to `done`.
pub fn as_person<T: 'static>(
    person: Option<Person>,
    work: impl FnOnce(&Path) -> Result<T, &'static str> + Send + 'static,
    done: impl FnOnce(Result<T, &'static str>) + Send + 'static,
) {
    let spawned = std::thread::Builder::new().name("remvanta-disk".into()).spawn(move || {
        let home = match &person {
            Some(person) if !person.0.here() => Err("nobody"),
            Some(person) => person.0.become_person(),
            None => std::env::home_dir().ok_or("failed"),
        };
        done(home.and_then(|home| work(&home)));
    });
    if spawned.is_err() {
        log!("files: no thread could be started");
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The name.
    pub n: String,
    /// `d` a folder, `f` a file, `o` anything else, which can only be seen.
    pub k: char,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub s: u64,
    /// When it last changed, in Unix seconds.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub m: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A folder to start from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub n: String,
    pub p: String,
}

#[derive(Debug, Default)]
pub struct Folder {
    pub path: String,
    /// The folder it is in. None at the top.
    pub parent: Option<String>,
    pub entries: Vec<Entry>,
    /// There is more in it than is listed.
    pub cut: bool,
}

/// A path from far, made sure of: absolute, with no way back up in it, and on a disk of this computer. On
/// Windows a network path would send the person's sign-in to whoever is named in it, and a
/// device path leads to pipes and raw disks.
pub fn local_path(text: &str) -> Result<PathBuf, &'static str> {
    if text.is_empty() || text.len() > LONGEST_PATH || text.contains('\0') {
        return Err("bad_path");
    }
    let path = Path::new(text);
    let mut parts = path.components();
    #[cfg(windows)]
    match parts.next() {
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)) => {}
        _ => return Err("bad_path"),
    }
    if parts.next() != Some(Component::RootDir) {
        return Err("bad_path");
    }
    let mut clean = path.ancestors().last().map(Path::to_path_buf).unwrap_or_default();
    #[cfg(windows)]
    {
        clean = PathBuf::from(format!("{}\\", &text[..2]));
    }
    for part in parts {
        match part {
            // A colon names a hidden stream inside a file on Windows.
            Component::Normal(name) if !(cfg!(windows) && name.to_string_lossy().contains(':')) => clean.push(name),
            _ => return Err("bad_path"),
        }
    }
    Ok(clean)
}

fn why(error: &std::io::Error) -> &'static str {
    match error.kind() {
        std::io::ErrorKind::NotFound => "not_found",
        std::io::ErrorKind::PermissionDenied => "not_allowed",
        _ => "failed",
    }
}

/// Where to begin: the person's own folders, then the disks.
pub fn places(home: &Path) -> Vec<Place> {
    let mut all = Vec::new();
    let mut add = |name: &str, path: PathBuf| {
        if path.is_dir()
            && let Some(p) = path.to_str()
        {
            all.push(Place { n: name.to_owned(), p: p.to_owned() });
        }
    };
    add("Home", home.to_owned());
    for name in ["Desktop", "Documents", "Downloads"] {
        add(name, home.join(name));
    }
    #[cfg(windows)]
    for letter in b'A'..=b'Z' {
        let disk = format!("{}:\\", letter as char);
        add(&disk, PathBuf::from(&disk));
    }
    #[cfg(not(windows))]
    add("/", PathBuf::from("/"));
    all
}

/// What is in a folder.
pub fn list(path: &Path) -> Result<Folder, &'static str> {
    let mut folder = Folder {
        path: path.to_str().ok_or("bad_path")?.to_owned(),
        parent: path.parent().and_then(Path::to_str).map(str::to_owned),
        ..Folder::default()
    };
    for entry in std::fs::read_dir(path).map_err(|e| why(&e))? {
        let Ok(entry) = entry else { continue };
        if folder.entries.len() >= MOST_ENTRIES {
            folder.cut = true;
            break;
        }
        // A name that is no text could not be asked for again.
        let Ok(n) = entry.file_name().into_string() else { continue };
        // A link is shown as what it leads to, where that can be seen.
        let about = std::fs::metadata(entry.path()).ok();
        let k = match &about {
            Some(about) if about.is_dir() => 'd',
            Some(about) if about.is_file() => 'f',
            _ => 'o',
        };
        let m = about.as_ref().and_then(|a| a.modified().ok()).and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let s = about.filter(|_| k == 'f').map_or(0, |a| a.len());
        folder.entries.push(Entry { n, k, s, m });
    }
    Ok(folder)
}

/// Opens a file to send it. What it is, is asked of the opened file and not of its name, which may
/// lead elsewhere a moment later.
pub fn open(path: &Path) -> Result<(File, String, u64), &'static str> {
    let name = path.file_name().and_then(|name| name.to_str()).ok_or("not_a_file")?.to_owned();
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A named pipe would otherwise wait for somebody to write into it.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path).map_err(|e| if path.is_dir() { "not_a_file" } else { why(&e) })?;
    let about = file.metadata().map_err(|e| why(&e))?;
    if !about.is_file() {
        return Err("not_a_file");
    }
    Ok((file, name, about.len()))
}

/// A file that is not complete yet. It is removed when it is dropped, by the person whose folder it is in.
#[derive(Debug)]
pub struct Part {
    path: PathBuf,
    /// Set when somebody else than this program's own user has to remove it.
    person: Option<Person>,
    kept: bool,
}

impl Part {
    /// Makes one with a name of its own in this folder, for this program's user alone.
    pub fn make(folder: &Path, prefix: &str, person: Option<Person>) -> Result<(File, Part), &'static str> {
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|_| "disk")?;
        let path = folder.join(format!("{prefix}{}", hex::encode(random)));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&path).map_err(|e| if why(&e) == "failed" { "disk" } else { why(&e) })?;
        Ok((file, Part { path, person, kept: false }))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Gives it its name, or the next free one like it. Nothing is ever replaced.
    pub fn keep(mut self, name: impl Fn(u32) -> PathBuf) -> Result<PathBuf, &'static str> {
        for attempt in 1..=999 {
            let path = name(attempt);
            // A hard link fails when the name is taken.
            let done = std::fs::hard_link(&self.path, &path).or_else(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    return Err(error);
                }
                // A disk without hard links, such as a USB stick: take the name first, then fill it.
                OpenOptions::new().write(true).create_new(true).open(&path)?;
                std::fs::rename(&self.path, &path).inspect_err(|_| drop(std::fs::remove_file(&path)))
            });
            match done {
                Ok(()) => {
                    let _ = std::fs::remove_file(&self.path);
                    self.kept = true;
                    return Ok(path);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => break,
            }
        }
        // This runs as the person already.
        let _ = std::fs::remove_file(&self.path);
        self.kept = true;
        Err("disk")
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        let path = std::mem::take(&mut self.path);
        match self.person.take() {
            None => drop(std::fs::remove_file(path)),
            Some(person) => {
                let remove = move |_: &Path| {
                    let _ = std::fs::remove_file(path);
                    Ok(())
                };
                as_person(Some(person), remove, |_| {});
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("remvanta-disk-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_paths_on_a_disk_of_this_computer_are_looked_at() {
        for bad in ["", "relative/file", "~", "..", "a\0b", "\\\\server\\share\\x", "\\\\.\\pipe\\x", "\\\\?\\C:\\x"] {
            assert_eq!(local_path(bad), Err("bad_path"), "{bad:?}");
        }
        assert_eq!(local_path(&"/a".repeat(3000)), Err("bad_path"));
        #[cfg(unix)]
        {
            assert_eq!(local_path("/"), Ok(PathBuf::from("/")));
            assert_eq!(local_path("/home//me/./x"), Ok(PathBuf::from("/home/me/x")));
            assert_eq!(local_path("/home/../etc"), Err("bad_path"));
        }
        #[cfg(windows)]
        {
            assert_eq!(local_path("C:\\"), Ok(PathBuf::from("C:\\")));
            assert_eq!(local_path("c:/Users/me"), Ok(PathBuf::from("c:\\Users\\me")));
            for bad in ["C:", "C:x", "C:\\a\\..\\b", "C:\\a.txt:hidden", "\\x", "/x", "//server/share"] {
                assert_eq!(local_path(bad), Err("bad_path"), "{bad:?}");
            }
        }
    }

    #[test]
    fn a_folder_is_listed_with_what_each_thing_is() {
        let dir = scratch("list");
        std::fs::create_dir(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), b"hello").unwrap();
        let folder = list(&dir).unwrap();
        assert_eq!(folder.parent.as_deref(), dir.parent().unwrap().to_str());
        assert!(!folder.cut);
        let kind = |name: &str| folder.entries.iter().find(|e| e.n == name).map(|e| (e.k, e.s));
        assert_eq!(kind("sub"), Some(('d', 0)));
        assert_eq!(kind("a.txt"), Some(('f', 5)));
        assert_eq!(list(&dir.join("gone")).err(), Some("not_found"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_a_real_file_is_opened_and_nothing_waits() {
        let dir = scratch("open");
        std::fs::write(dir.join("a.txt"), b"hello").unwrap();
        let (_, name, size) = open(&dir.join("a.txt")).unwrap();
        assert_eq!((name.as_str(), size), ("a.txt", 5));
        assert_eq!(open(&dir).err(), Some("not_a_file"));
        #[cfg(unix)]
        {
            let pipe = dir.join("pipe");
            let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
            // SAFETY: the name ends with a zero and lives until the call returns.
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert_eq!(open(&pipe).err(), Some("not_a_file"));
            assert_eq!(open(Path::new("/dev/zero")).err(), Some("not_a_file"));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_part_file_goes_unless_it_is_kept_and_never_replaces_one() {
        let dir = scratch("part");
        let (_, part) = Part::make(&dir, ".part-", None).unwrap();
        let at = part.path().to_owned();
        assert!(at.exists());
        drop(part);
        assert!(!at.exists());

        std::fs::write(dir.join("x"), b"mine").unwrap();
        let (_, part) = Part::make(&dir, ".part-", None).unwrap();
        let to = dir.clone();
        let saved = part.keep(move |n| to.join(if n == 1 { "x".to_owned() } else { format!("x ({n})") })).unwrap();
        assert_eq!(saved, dir.join("x (2)"));
        assert_eq!(std::fs::read(dir.join("x")).unwrap(), b"mine");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no part is left");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn at_the_lock_screen_nothing_is_touched() {
        struct Away;
        impl AsPerson for Away {
            fn here(&self) -> bool {
                false
            }
            fn become_person(&self) -> Result<PathBuf, &'static str> {
                panic!("nobody is there")
            }
        }
        let (tell, told) = std::sync::mpsc::channel();
        as_person(Some(Person(Arc::new(Away))), |_| Ok(()), move |result| tell.send(result).unwrap());
        assert_eq!(told.recv().unwrap(), Err("nobody"));
    }
}
