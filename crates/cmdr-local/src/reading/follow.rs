//! How a listing learns whether a child link points at a folder, without touching what it
//! must not and without waiting on what's dead.
//!
//! Every lister `lstat`s (or bulk-reads) an entry and gets the LINK's own facts; whether the
//! link's target is a folder takes one more `stat` that follows it. That `stat` is where a
//! link into `~/Library/Messages` raised a macOS privacy prompt over the Full Disk Access
//! question, and where a link onto a dead mount stalled the whole listing (#2116). A
//! [`LinkFollow`] answers it in two steps:
//!
//! 1. **The gate.** While the Full Disk Access question is on screen
//!    ([`ListingHost::full_disk_access_pending`], read ONCE per listing), the link is resolved
//!    hop by hop WITHOUT touching a place a privacy rule covers (`tcc_paths`): the first
//!    protected hop ends the walk, and the link lists with an unknown kind (`is_directory`
//!    false, the same as a link to a file). Nothing was followed.
//! 2. **The bound.** The follow itself runs on one helper thread per listing, waited on for
//!    [`FOLLOW_BUDGET`]. A follow that overruns (a dead mount) trips the listing's breaker: it
//!    and every later link in this listing list with an unknown kind, and the stuck thread is
//!    left to finish alone. A listing waits on a dead mount at most one budget.
//!
//! Non-links never reach this: the caller asks only for an entry whose own record says link.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use cmdr_fs::tcc_paths::is_potentially_tcc_restricted;
use cmdr_fs::volume::host::listings::ListingHost;

use super::platform;

/// The most one listing waits on a link's target before it stops following links.
const FOLLOW_BUDGET: Duration = if crate::TEST_FAST_PATHS {
    Duration::from_millis(200)
} else {
    Duration::from_secs(2)
};

/// More link hops than this in one resolution is a loop (the kernel's own limit is 32 on macOS and 40 on Linux).
const MAX_HOPS: usize = 40;

/// Whether `path`'s `stat` says folder. A fn pointer so a test can swap in a stat that hangs.
type IsDir = fn(&Path) -> bool;

fn stat_is_dir(path: &Path) -> bool {
    platform::stat(path).is_ok_and(|m| m.is_dir())
}

/// One listing's way of following links. Build one per listing (or per single-entry stat) and
/// share it by reference with every lister that builds the listing's entries.
pub(crate) struct LinkFollow {
    /// The Full Disk Access question was on screen when the listing started.
    fda_pending: bool,
    /// A follow overran its budget: no later link in this listing is followed.
    tripped: AtomicBool,
    /// The helper thread's mailbox, made on the first follow.
    worker: Mutex<Option<Worker>>,
    is_dir: IsDir,
}

struct Worker {
    jobs: Sender<PathBuf>,
    answers: mpsc::Receiver<bool>,
}

impl LinkFollow {
    /// The follower for one listing, asking `listings` ONCE whether the Full Disk Access
    /// question is on screen.
    pub(crate) fn of(listings: &dyn ListingHost) -> Self {
        Self::new(listings.full_disk_access_pending(), stat_is_dir)
    }

    /// A follower with no Full Disk Access gate, bounded all the same: for a listing whose
    /// caller has no host to ask (a test). ❌ Production code builds [`LinkFollow::of`].
    pub(crate) fn ungated() -> Self {
        Self::new(false, stat_is_dir)
    }

    fn new(fda_pending: bool, is_dir: IsDir) -> Self {
        Self {
            fda_pending,
            tripped: AtomicBool::new(false),
            worker: Mutex::new(None),
            is_dir,
        }
    }

    /// A follower whose `stat` is `is_dir`, with the gate as given.
    #[cfg(test)]
    pub(crate) fn with_stat(fda_pending: bool, is_dir: IsDir) -> Self {
        Self::new(fda_pending, is_dir)
    }

    /// Whether the link at `link` points at a folder. `false` for a link to a file, a broken
    /// link, and every link this follower won't follow (a protected target while the Full
    /// Disk Access question is open, anything after a stalled follow).
    pub(crate) fn target_is_dir(&self, link: &Path) -> bool {
        if self.tripped.load(Ordering::Relaxed) {
            return false;
        }
        if !self.fda_pending {
            return self.bounded(link.to_path_buf());
        }
        match resolve_clear_of_protected(link) {
            Some(target) => self.bounded(target),
            None => false,
        }
    }

    /// `is_dir(path)`, waited on for [`FOLLOW_BUDGET`].
    fn bounded(&self, path: PathBuf) -> bool {
        let mut slot = self.worker.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.is_none() {
            *slot = spawn_worker(self.is_dir);
        }
        let Some(worker) = slot.as_ref() else {
            // No thread to be had: answer inline, as every lister did before the bound.
            return (self.is_dir)(&path);
        };
        let answer = match worker.jobs.send(path) {
            Ok(()) => await_answer(&worker.answers),
            Err(_) => Err(RecvTimeoutError::Disconnected),
        };
        match answer {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => {
                self.tripped.store(true, Ordering::Relaxed);
                log::warn!("a link's target took over {FOLLOW_BUDGET:?} to answer; this listing stops following links");
                *slot = None;
                false
            }
            Err(RecvTimeoutError::Disconnected) => {
                *slot = None;
                false
            }
        }
    }
}

/// How long the asking side busy-waits for an answer before it sleeps. A follow is a few microseconds
/// of `stat` and a sleeping thread takes about as long to wake, so a listing of thousands of
/// links would pay that wake twice per link; spinning keeps the hand-off in the tens of
/// nanoseconds, and a follow that outlasts it (a cold or network target) sleeps like any wait.
const ASK_SPIN: Duration = Duration::from_micros(30);

/// How long the helper busy-waits for its next job. Short: a link-dense folder sends the next
/// one microseconds after the last, and a sparse one shouldn't keep a second core busy between
/// links.
const WORK_SPIN: Duration = Duration::from_micros(20);

/// The answer to the job just sent: spins for [`ASK_SPIN`], then sleeps up to [`FOLLOW_BUDGET`].
fn await_answer(answers: &mpsc::Receiver<bool>) -> Result<bool, RecvTimeoutError> {
    let spin_until = Instant::now() + ASK_SPIN;
    loop {
        match answers.try_recv() {
            Ok(answer) => return Ok(answer),
            Err(TryRecvError::Disconnected) => return Err(RecvTimeoutError::Disconnected),
            Err(TryRecvError::Empty) if Instant::now() < spin_until => std::hint::spin_loop(),
            Err(TryRecvError::Empty) => return answers.recv_timeout(FOLLOW_BUDGET),
        }
    }
}

/// The helper's next job: spins for [`WORK_SPIN`] after the last one (the next link of the same
/// listing is microseconds away), then sleeps until one comes or the listing is done (`None`).
fn next_job(inbox: &mpsc::Receiver<PathBuf>) -> Option<PathBuf> {
    let spin_until = Instant::now() + WORK_SPIN;
    loop {
        match inbox.try_recv() {
            Ok(path) => return Some(path),
            Err(TryRecvError::Disconnected) => return None,
            Err(TryRecvError::Empty) if Instant::now() < spin_until => std::hint::spin_loop(),
            Err(TryRecvError::Empty) => return inbox.recv().ok(),
        }
    }
}

/// Makes the helper thread, `None` when the OS won't give one.
fn spawn_worker(is_dir: IsDir) -> Option<Worker> {
    let (jobs, inbox) = mpsc::channel::<PathBuf>();
    let (outbox, answers) = mpsc::channel::<bool>();
    std::thread::Builder::new()
        .name("link-follow".to_string())
        .spawn(move || {
            while let Some(path) = next_job(&inbox) {
                if outbox.send(is_dir(&path)).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Worker { jobs, answers })
}

/// Where the link at `link` ends, resolved one component at a time and refusing (`None`) the
/// moment the walk would touch a place a privacy rule covers, or fail to read a hop. Every
/// component is checked BEFORE it's looked at, so a link to a link to `~/Library/Messages`,
/// or through a folder link into it, never reaches the place. The link's own folder is the
/// listing's, so it's taken as read.
///
/// ❗ Runs only while the Full Disk Access question is open: it costs an `lstat` per component.
fn resolve_clear_of_protected(link: &Path) -> Option<PathBuf> {
    let name = link.file_name()?.to_os_string();
    let mut done = link.parent()?.to_path_buf();
    let mut todo: VecDeque<OsString> = VecDeque::from([name]);
    let mut hops = 0;
    while let Some(part) = todo.pop_front() {
        if part == ".." {
            done.pop();
            continue;
        }
        let candidate = done.join(&part);
        if is_potentially_tcc_restricted(&candidate) {
            return None;
        }
        if !platform::lstat(&candidate).ok()?.file_type().is_symlink() {
            done = candidate;
            continue;
        }
        hops += 1;
        if hops > MAX_HOPS {
            return None;
        }
        let target = std::fs::read_link(&candidate).ok()?;
        let mut parts = Vec::new();
        for component in target.components() {
            match component {
                Component::RootDir | Component::Prefix(_) => {
                    done = PathBuf::from(component.as_os_str());
                    parts.clear();
                }
                Component::CurDir => {}
                Component::ParentDir => parts.push(OsString::from("..")),
                Component::Normal(normal) => parts.push(normal.to_os_string()),
            }
        }
        for part in parts.into_iter().rev() {
            todo.push_front(part);
        }
    }
    Some(done)
}

#[cfg(test)]
#[path = "follow_test.rs"]
mod follow_test;
