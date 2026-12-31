//! Where a Cmdr on a given data dir listens for agents: a Unix domain socket inside an
//! owner-only folder of the data dir, or on Windows a named pipe whose name hashes the data dir.
//! One per data dir, the instance lock's own unit, so a dev build, a worktree build, and the
//! installed app each answer only their own agents.
//!
//! A socket's path has a limit the data dir can pass (a long account name does it), so a longer one gets a
//! short folder of its own, in a folder of the OS that only this user can write in ([`SocketPlace`]).

mod platform;

use std::path::{Path, PathBuf};

/// The owner-only folder the socket sits in. The folder's mode is the first gate: another user
/// can't reach the socket at all.
pub const SOCKET_DIR_NAME: &str = "agent-socket";

/// The socket's file name inside [`SOCKET_DIR_NAME`].
pub const SOCKET_FILE_NAME: &str = "cmdr.sock";

/// The longest socket path both kernels take, in bytes, without the NUL: `sun_path` holds 104 bytes
/// on macOS, 108 on Linux. One number, the smaller, so a data dir works the same on either.
pub const MAX_SOCKET_PATH_BYTES: usize = 103;

/// The usual folder of the socket for a Cmdr on `data_dir`. Whoever opens or makes one asks [`SocketPlace::of`],
/// which knows where it goes when this one's path is too long.
pub fn socket_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(SOCKET_DIR_NAME)
}

/// The usual socket of a Cmdr on `data_dir` (Unix), as [`socket_dir`] is its usual folder.
pub fn socket_path(data_dir: &Path) -> PathBuf {
    socket_dir(data_dir).join(SOCKET_FILE_NAME)
}

/// Whether `path` fits in a socket address.
pub fn fits_in_a_socket_address(path: &Path) -> bool {
    path.as_os_str().len() <= MAX_SOCKET_PATH_BYTES
}

/// The start of a short folder's name. A hash of the data dir follows.
const SHORT_DIR_PREFIX: &str = "cmdr-agent-";

/// Where the socket of a Cmdr on one data dir goes: [`socket_dir`], or a short folder when that path is too
/// long. ❗ Both sides ask this, so they can't pick two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketPlace {
    dir: PathBuf,
    short: bool,
}

/// Why a data dir has no [`SocketPlace`].
#[derive(Debug)]
pub enum NoPlace {
    /// The usual path is too long, and this system has no folder for a short one.
    TooLong,
    /// The folder a short one would go in is open to somebody else.
    NotOurs,
    /// The OS doesn't say which folder `at` is, or whose: the data dir, or the one a short one would go in.
    Io { at: PathBuf, err: std::io::Error },
}

impl SocketPlace {
    /// Where the Cmdr on `data_dir` listens (Unix).
    pub fn of(data_dir: &Path) -> Result<Self, NoPlace> {
        Self::with(data_dir, platform::short_home)
    }

    /// [`of`](Self::of), with `short_home` for the folder that short ones go in, asked only when it's needed.
    pub fn with(
        data_dir: &Path,
        short_home: impl FnOnce() -> Result<Option<PathBuf>, NoPlace>,
    ) -> Result<Self, NoPlace> {
        let usual = |data_dir: &Path| {
            let usual = Self {
                dir: socket_dir(data_dir),
                short: false,
            };
            fits_in_a_socket_address(&usual.path()).then_some(usual)
        };
        if let Some(usual) = usual(data_dir) {
            return Ok(usual);
        }
        // As the disk names it, so a slash too many or a link on the way leads both sides to one folder. Where that
        // name fits, it's the usual folder, which a side that was given a shorter spelling uses too.
        let real = data_dir.canonicalize();
        if let Some(usual) = real.as_deref().ok().and_then(usual) {
            return Ok(usual);
        }
        let home = short_home()?.ok_or(NoPlace::TooLong)?;
        let real = real.map_err(|err| NoPlace::Io {
            at: data_dir.to_path_buf(),
            err,
        })?;
        let short = Self {
            dir: home.join(format!(
                "{SHORT_DIR_PREFIX}{}",
                hashed(real.as_os_str().as_encoded_bytes(), 8)
            )),
            short: true,
        };
        match fits_in_a_socket_address(&short.path()) {
            true => Ok(short),
            false => Err(NoPlace::TooLong),
        }
    }

    /// The owner-only folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The socket in it.
    pub fn path(&self) -> PathBuf {
        self.dir.join(SOCKET_FILE_NAME)
    }

    /// Whether it's the short one, outside the data dir.
    pub fn is_short(&self) -> bool {
        self.short
    }
}

/// The first `bytes` bytes of the hash of `key`, in hex.
fn hashed(key: &[u8], bytes: usize) -> String {
    let digest = <sha2::Sha256 as sha2::Digest>::digest(key);
    digest.iter().take(bytes).map(|byte| format!("{byte:02x}")).collect()
}

/// The pipe a Cmdr on `data_dir` listens on (Windows). Hashed, because a pipe name can't hold a
/// path's `\`; lowercased first, since Windows paths are case-insensitive.
pub fn pipe_name(data_dir: &Path) -> String {
    let key = data_dir.to_string_lossy().to_lowercase();
    format!(r"\\.\pipe\cmdr-agent-{}", hashed(key.as_bytes(), 16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_sits_in_its_own_folder_of_the_data_dir() {
        let dir = Path::new("/Users/test_user_1/Library/Application Support/com.veszelovszki.cmdr");
        assert_eq!(socket_path(dir), dir.join("agent-socket").join("cmdr.sock"));
        assert!(fits_in_a_socket_address(&socket_path(dir)));
    }

    #[test]
    fn a_path_past_the_kernels_limit_doesnt_fit() {
        let long = format!("/{}", "a".repeat(MAX_SOCKET_PATH_BYTES));
        assert!(!fits_in_a_socket_address(Path::new(&long)));
        let exact = format!("/{}", "a".repeat(MAX_SOCKET_PATH_BYTES - 1));
        assert!(fits_in_a_socket_address(Path::new(&exact)));
    }

    /// What the kernel names a user's own folder on a Mac, at its longest.
    const MAC_HOME: &str = "/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/0";

    fn under(home: &Path) -> impl FnOnce() -> Result<Option<PathBuf>, NoPlace> {
        let home = home.to_path_buf();
        || Ok(Some(home))
    }

    /// ❗ An older `cmdr` or an older app looks there and nowhere else.
    #[test]
    fn a_path_that_fits_stays_the_usual_one_and_asks_for_no_other_folder() {
        for name in [1, 23] {
            let dir = PathBuf::from(format!(
                "/Users/{}/Library/Application Support/com.veszelovszki.cmdr",
                "a".repeat(name)
            ));
            let place = SocketPlace::with(&dir, || panic!("nobody needs it")).expect("a place");
            assert_eq!(place.path(), socket_path(&dir));
            assert!(!place.is_short());
        }
    }

    #[test]
    fn a_path_thats_too_long_gets_a_short_one_that_every_spelling_of_the_folder_shares() {
        let root = tempfile::tempdir().expect("tempdir");
        let deep = root.path().join("d".repeat(60)).join("e".repeat(60));
        let other = root.path().join("d".repeat(60)).join("f".repeat(60));
        for dir in [&deep, &other] {
            std::fs::create_dir_all(dir).expect("mkdir");
        }
        let place = |dir: &Path| SocketPlace::with(dir, under(Path::new(MAC_HOME))).expect("a place");
        let short = place(&deep);
        assert!(short.is_short());
        assert!(short.dir().starts_with(MAC_HOME));
        assert!(fits_in_a_socket_address(&short.path()), "{short:?}");
        assert_eq!(place(&deep.join("..").join("e".repeat(60)).join("")), short);
        assert_ne!(place(&other), short, "one folder for each data dir");
    }

    /// One side may be given the folder by a long link, and the other by its own short name.
    #[cfg(unix)]
    #[test]
    fn a_long_spelling_of_a_short_folder_leads_to_the_usual_place() {
        let root = tempfile::Builder::new()
            .prefix("ca")
            .tempdir_in("/tmp")
            .expect("tempdir");
        let real = root.path().canonicalize().expect("a real path").join("data");
        std::fs::create_dir(&real).expect("mkdir");
        let long = root.path().join("l".repeat(120));
        std::os::unix::fs::symlink(&real, &long).expect("a link");
        let at = |dir: &Path| SocketPlace::with(dir, || panic!("nobody needs it")).expect("a place");
        assert_eq!(at(&long), at(&real));
        assert_eq!(at(&long).path(), socket_path(&real));
    }

    /// ❗ An app and a `cmdr` of two versions meet at this name. ❌ Never change how it's made.
    #[test]
    fn the_short_folders_name_is_pinned() {
        assert_eq!(hashed(b"/Users/test_user_1/data", 8), "5e832b7b72f3d553");
        assert_eq!(SHORT_DIR_PREFIX, "cmdr-agent-");
    }

    #[test]
    fn without_a_folder_for_a_short_one_the_path_is_too_long() {
        let deep = PathBuf::from(format!("/{}", "d".repeat(120)));
        assert!(matches!(SocketPlace::with(&deep, || Ok(None)), Err(NoPlace::TooLong)));
        let deep_home = PathBuf::from(format!("/{}", "h".repeat(100)));
        let root = tempfile::tempdir().expect("tempdir");
        let real = root.path().join("d".repeat(120));
        std::fs::create_dir(&real).expect("mkdir");
        assert!(matches!(
            SocketPlace::with(&real, under(&deep_home)),
            Err(NoPlace::TooLong)
        ));
        assert!(matches!(
            SocketPlace::with(&deep, || Err(NoPlace::NotOurs)),
            Err(NoPlace::NotOurs)
        ));
    }

    /// Nobody can have made a socket for a data dir that isn't there.
    #[test]
    fn a_long_data_dir_that_isnt_there_says_so() {
        let gone = PathBuf::from(format!("/{}", "d".repeat(120)));
        let answer = SocketPlace::with(&gone, under(Path::new(MAC_HOME)));
        assert!(matches!(answer, Err(NoPlace::Io { err, .. }) if err.kind() == std::io::ErrorKind::NotFound));
    }

    #[test]
    fn the_pipe_name_is_one_per_data_dir_whatever_the_case() {
        let a = pipe_name(Path::new(r"C:\Users\test_user_1\AppData\Roaming\com.veszelovszki.cmdr"));
        let b = pipe_name(Path::new(r"c:\users\TEST_USER_1\appdata\roaming\com.veszelovszki.cmdr"));
        let dev = pipe_name(Path::new(
            r"C:\Users\test_user_1\AppData\Roaming\com.veszelovszki.cmdr-dev",
        ));
        assert_eq!(a, b);
        assert_ne!(a, dev);
        assert!(a.starts_with(r"\\.\pipe\cmdr-agent-"));
        assert_eq!(a.len(), r"\\.\pipe\cmdr-agent-".len() + 32);
    }
}
