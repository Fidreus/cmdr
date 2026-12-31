//! Dates of files on a share this computer's OS mounted.
//!
//! macOS shows a file saved through its own mount with a date of its own making, and swaps it for the
//! server's at the next open, 10 to 110 ms off (#2538). Worse, a save of the same length shows no new
//! date at all until then, or for about three seconds. (Both verified on macOS 27.2 with `smbfs` over
//! the Samba fixture, `lstat` around each step, 2026-12-26.)
//!
//! ❗ So whoever holds a file to its date opens it first, both times: before the look that its bytes
//! are read after, or an untouched file reads as changed, and before the last look, or a save goes
//! unseen. ❌ Never forgive a date that moved instead: one that a save moved looks the same.
//!
//! Opening is enough, nothing has to be read, and macOS keeps the file open for the read that follows.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cmdr_fs::ignore_poison::IgnorePoison;

/// What came of [`MountedDates::settle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Settled {
    /// The disk shows its dates as they are, or there's no file to open.
    AsShown,
    /// The file was opened, so its date is the server's from here on: look again.
    Opened,
    /// It wouldn't open, so a save may be hiding behind the date it shows.
    Refused,
}

/// Settles the dates of one operation's files, and remembers whether the last folder is on a mount.
// DEFAULT-OK: empty has asked about no folder yet
#[derive(Default)]
pub(crate) struct MountedDates {
    last_folder: Mutex<Option<(PathBuf, bool)>>,
}

impl MountedDates {
    /// Has the OS show the date the server keeps for the local file at `file`. Blocking.
    pub(crate) fn settle(&self, file: &Path) -> Settled {
        if !self.is_on_a_mount(file) {
            return Settled::AsShown;
        }
        // Opening a pipe waits for its other end, and opening a link opens what it leads to.
        if !cmdr_fs::disk::symlink_metadata(file).is_ok_and(|metadata| metadata.is_file()) {
            return Settled::AsShown;
        }
        match cmdr_fs::disk::open(file) {
            Ok(_) => {
                #[cfg(test)]
                played::opened(file);
                Settled::Opened
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Settled::AsShown,
            Err(_) => Settled::Refused,
        }
    }

    /// Whether the folder of `file` is on a share the OS mounted ([`is_on_a_mounted_share`]). Blocking.
    pub(crate) fn is_on_a_mount(&self, file: &Path) -> bool {
        let Some(folder) = file.parent() else { return false };
        let mut last = self.last_folder.lock_ignore_poison();
        if let Some((asked, answer)) = &*last
            && asked == folder
        {
            return *answer;
        }
        let answer = is_on_a_mounted_share(folder);
        *last = Some((folder.to_path_buf(), answer));
        answer
    }
}

/// Whether `folder` is on a share the OS mounted, or on one a test plays. One `statfs`, which can wait as long
/// as the server does.
pub(crate) fn is_on_a_mounted_share(folder: &Path) -> bool {
    #[cfg(test)]
    if played::is_on_one(folder) {
        return true;
    }
    crate::local_disk::is_on_network_mount(folder)
}

/// A folder that plays a mounted share.
#[cfg(test)]
pub(crate) mod played {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::SystemTime;

    use cmdr_fs::ignore_poison::IgnorePoison;

    /// The dates waiting for the next open of their file.
    type Waiting = Arc<Mutex<HashMap<PathBuf, SystemTime>>>;
    /// What the next settling of a file does before it answers: a server that takes its time.
    type Slow = Arc<Mutex<HashMap<PathBuf, Box<dyn FnOnce() + Send>>>>;

    static MOUNTS: Mutex<Vec<(PathBuf, Waiting, Slow)>> = Mutex::new(Vec::new());

    /// Plays one until it's dropped.
    pub(crate) struct PlayedMount {
        root: PathBuf,
        waiting: Waiting,
        slow: Slow,
    }

    impl PlayedMount {
        pub(crate) fn at(root: &Path) -> Self {
            let (waiting, slow) = (Waiting::default(), Slow::default());
            MOUNTS
                .lock_ignore_poison()
                .push((root.to_path_buf(), Arc::clone(&waiting), Arc::clone(&slow)));
            Self {
                root: root.to_path_buf(),
                waiting,
                slow,
            }
        }

        /// Has the next open that settles `file` take as long as `wait` does.
        pub(crate) fn hold_the_open_of(&self, file: &Path, wait: impl FnOnce() + Send + 'static) {
            self.slow
                .lock_ignore_poison()
                .insert(file.to_path_buf(), Box::new(wait));
        }

        /// Saves `bytes` into the file at `file`, which goes on showing `shown` until someone opens
        /// it, and the server's date `kept` from then on.
        pub(crate) fn save(&self, file: &Path, bytes: &[u8], shown: SystemTime, kept: SystemTime) {
            std::fs::write(file, bytes).expect("save");
            date(file, shown);
            self.waiting.lock_ignore_poison().insert(file.to_path_buf(), kept);
        }

        /// What any open does, a copy's own included.
        pub(crate) fn opened(&self, file: &Path) {
            if let Some(kept) = self.waiting.lock_ignore_poison().remove(file) {
                date(file, kept);
            }
        }

        /// Opens every file whose date still waits.
        pub(crate) fn open_all(&self) {
            for (file, kept) in self.waiting.lock_ignore_poison().drain() {
                date(&file, kept);
            }
        }
    }

    impl Drop for PlayedMount {
        fn drop(&mut self) {
            MOUNTS.lock_ignore_poison().retain(|(root, ..)| *root != self.root);
        }
    }

    pub(super) fn is_on_one(folder: &Path) -> bool {
        MOUNTS
            .lock_ignore_poison()
            .iter()
            .any(|(root, ..)| folder.starts_with(root))
    }

    pub(super) fn opened(file: &Path) {
        let slow = MOUNTS
            .lock_ignore_poison()
            .iter()
            .find_map(|(_, _, slow)| slow.lock_ignore_poison().remove(file));
        // ❗ With no lock held: other tests' mounts are in the same list.
        if let Some(wait) = slow {
            wait();
        }
        for (root, waiting, _) in &*MOUNTS.lock_ignore_poison() {
            if file.starts_with(root)
                && let Some(kept) = waiting.lock_ignore_poison().remove(file)
            {
                date(file, kept);
            }
        }
    }

    fn date(file: &Path, at: SystemTime) {
        std::fs::File::options()
            .write(true)
            .open(file)
            .and_then(|file| file.set_modified(at))
            .expect("date it");
    }
}
