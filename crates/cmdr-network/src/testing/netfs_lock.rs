//! One NetFS test at a time on this machine, for the suites here and the app's live ones.

/// The machine-wide right to call NetFS against the fixture stack, held for a test's
/// whole body. Every test that reaches `NetFSMountURLSync` takes it first.
///
/// Why: the macOS SMB client hands a new mount any live session to the same HOSTNAME,
/// whatever the port, and every fixture is `localhost`. `needs_own_session` forces a
/// fresh one only against sessions it can SEE, which are mounts; a session whose mount
/// is still in flight in another process is invisible to it. So under a parallel lane,
/// `café` (unicode, 11484) rode the guest test's half-open session to 11480, the guest
/// server answered `couldn't find service café`, and NetFS came back `ENOENT`:
/// `ShareNotFound` in ~0.2 s, passing alone. The guest server's log showed `private`
/// and `no-such-share` arriving there too, so the refusal tests were passing on the
/// wrong server's answer. (Verified on macOS 27.0 against Samba 4.23.8 at log level 3,
/// NetAuthSysAgent logging `checkForDfsReferral … No such file or directory`,
/// 2026-10-11.)
///
/// An `flock` rather than a nextest group: it also serializes the lanes of sibling
/// worktrees, which share the one stack and the one kernel SMB client. ❌ Don't drop it
/// from a test because that test "only gets refused": a refused mount still opens the
/// session another test can ride.
pub struct NetfsFixtureLock {
    _lock: std::fs::File,
}

impl NetfsFixtureLock {
    pub fn acquire() -> Self {
        // allowed-fixed-temp-dir: the lock must be shared by every process and sibling worktree on the machine, see above
        let path = std::env::temp_dir().join("cmdr-netfs-fixture-tests.lock");
        let file = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .unwrap_or_else(|error| panic!("couldn't open the NetFS test lock at {}: {error}", path.display()));
        // allowed-lock-poison: `File::lock` is an `flock` on the lock file, not a `Mutex`, so there's no poison to recover; a lock that can't be taken must stop the test
        file.lock()
            .unwrap_or_else(|error| panic!("couldn't take the NetFS test lock at {}: {error}", path.display()));
        Self { _lock: file }
    }
}
