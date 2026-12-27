//! A folder for one test. It goes when the test ends, also when the test fails.
//!
//! The desktop app's tests use this file too (`#[path]` in its `main.rs`).

use std::{
    fs, io,
    ops::Deref,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

/// Make it before what works in it: what is made last ends first, and Windows removes no
/// file that is still open.
pub struct TestFolder {
    path: PathBuf,
    may_be_held: bool,
}

impl TestFolder {
    /// A new, empty folder. A test that leaves something open in it, or still writes to it, fails.
    pub fn new(name: &str) -> TestFolder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("remvanta-test-{name}-{}-{number}", std::process::id()));
        // From an earlier run that was ended from outside and had the same number.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TestFolder { path, may_be_held: false }
    }

    /// For a test that starts the whole core: its log is one for the program and stays open
    /// until the program ends, so on Windows the folder may stay.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn with_log(name: &str) -> TestFolder {
        let mut folder = TestFolder::new(name);
        folder.may_be_held = cfg!(windows);
        folder
    }
}

impl Deref for TestFolder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TestFolder {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        // A thread that is just ending may still hold a file.
        let end = Instant::now() + Duration::from_secs(2);
        let error = loop {
            // A failed test may have left the folder closed to its owner.
            #[cfg(unix)]
            let _ = fs::set_permissions(&self.path, std::os::unix::fs::PermissionsExt::from_mode(0o700));
            match fs::remove_dir_all(&self.path) {
                Ok(()) => return,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return,
                Err(error) if self.may_be_held || Instant::now() > end => break error,
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        // A second panic would end all tests and hide the first.
        if !self.may_be_held && !std::thread::panicking() {
            panic!("{} could not be removed: {error}", self.path.display());
        }
    }
}

#[test]
fn the_folder_goes_also_when_the_test_fails() {
    let folder = TestFolder::new("goes");
    let path = folder.to_path_buf();
    fs::write(folder.join("file"), "x").unwrap();
    drop(folder);
    assert!(!path.exists());

    let failed = std::thread::spawn(|| {
        let folder = TestFolder::new("fails");
        fs::write(folder.join("file"), "x").unwrap();
        // Without the message of a panic, which would look like a real failure.
        std::panic::resume_unwind(Box::new(folder.to_path_buf()));
    });
    let path = failed.join().unwrap_err().downcast::<PathBuf>().unwrap();
    assert!(!path.exists());
}
