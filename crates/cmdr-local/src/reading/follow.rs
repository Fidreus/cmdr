//! How a listing learns whether a child link points at a folder, without touching what it
//! must not and without waiting on what's dead.
//!
//! Every lister reads a link's OWN facts (an `lstat`, or a bulk record); whether its target is
//! a folder takes a `stat` that follows it. That `stat` is where a link into
//! `~/Library/Messages` raised a macOS privacy prompt over the Full Disk Access question, and
//! where a link onto a dead mount stalled the whole listing (#2116). So no lister follows: it
//! lists a link with `is_directory` false, and once the listing is read, ONE batch asks
//! [`LinkFollow::kinds`] about every link, which then:
//!
//! 1. **Gates** (only while the Full Disk Access question is on screen,
//!    [`ListingHost::full_disk_access_pending`], asked once per listing). Each link is
//!    resolved to the place it physically is (`cmdr_fs::physical_walk`, from the folder's
//!    canonical path, so a `..` after a symlinked ancestor lands where the OS lands), every
//!    component checked against `cmdr_fs::tcc_paths` BEFORE it's looked at. A refused target
//!    stays a link with an unknown kind: nothing was followed. When the question isn't open,
//!    this step is skipped and the follow is the plain `stat` it always was.
//! 2. **Bounds.** The whole walk and `stat` run on ONE process-wide helper thread, answers
//!    streamed back and waited on with a plain blocking `recv_timeout` (no spinning): one
//!    wake per listing. An answer that overruns [`FOLLOW_BUDGET`] (a dead mount, in any
//!    component or in the `stat`) leaves that link unfollowed and the rest of the batch goes on
//!    to a fresh helper, at most [`MAX_STALLS`] times a listing. The stuck helper is detached
//!    (it exits the moment its call returns), the link it hung on is remembered
//!    (`STUCK_LINKS`) so the next listing skips it without waiting, and no more than
//!    [`MAX_DETACHED`] detached helpers ever live at once, so a hard-hung mount can't leak
//!    threads however often it's listed.
//!
//! A link that stays unfollowed is a link of unknown kind: the pane lists it as a link, and
//! opening it asks the target then (`entry-activation.ts`).

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use cmdr_fs::physical_walk::{Step, resolve_physical};
use cmdr_fs::tcc_paths::is_potentially_tcc_restricted;
use cmdr_fs::volume::host::listings::ListingHost;

use super::platform;

/// How long a listing waits on the helper before it gives the link it hung on up.
const FOLLOW_BUDGET: Duration = if crate::TEST_FAST_PATHS {
    Duration::from_millis(200)
} else {
    Duration::from_secs(1)
};

/// The most stalls one listing waits out: it costs at most this many budgets.
const MAX_STALLS: usize = 2;

/// The most detached (stuck) helper threads alive at once.
const MAX_DETACHED: usize = 4;

fn stat_is_dir(path: &Path) -> bool {
    platform::stat(path).is_ok_and(|m| m.is_dir())
}

/// A listing's way of following links: whether the Full Disk Access question was open when it
/// started.
#[derive(Clone, Copy)]
pub(crate) struct LinkFollow {
    fda_pending: bool,
}

impl LinkFollow {
    /// The follower for one listing, asking `listings` ONCE whether the Full Disk Access
    /// question is on screen.
    pub(crate) fn of(listings: &dyn ListingHost) -> Self {
        Self {
            fda_pending: listings.full_disk_access_pending(),
        }
    }

    /// For each of `links` (native paths of links), whether it points at a folder: one
    /// hand-off to the helper for the whole batch. `false` for a link to a file, a broken
    /// link, and every link this follower won't or can't follow.
    pub(crate) fn kinds(&self, links: &[PathBuf]) -> Vec<bool> {
        run(links, Decide::Real(self.fda_pending), FOLLOW_BUDGET)
    }

    /// [`kinds`](Self::kinds) of one link.
    pub(crate) fn kind(&self, link: &Path) -> bool {
        self.kinds(&[link.to_path_buf()]).first().copied().unwrap_or(false)
    }
}

/// How the helper decides one link.
#[derive(Clone)]
enum Decide {
    /// The real follow; `true` gates it on Full Disk Access first.
    Real(bool),
    /// A test's own answer.
    #[cfg(test)]
    Custom(Arc<dyn Fn(&Path) -> bool + Send + Sync>),
}

/// The helper's memory of the last folder it resolved: its canonical path, so a listing's
/// links canonicalize their folder once.
type ParentCache = Option<(PathBuf, Option<PathBuf>)>;

impl Decide {
    fn decide(&self, link: &Path, cache: &mut ParentCache) -> bool {
        match self {
            Self::Real(false) => stat_is_dir(link),
            Self::Real(true) => gated_is_dir(link, cache),
            #[cfg(test)]
            Self::Custom(answer) => answer(link),
        }
    }
}

/// The follow with the gate: resolve `link` physically, refusing the moment the walk would
/// touch a place a privacy rule covers, then `stat` where it ends. The link's own folder is the
/// listing's, so it's taken as read (and canonicalized, so `..` pops physical ancestors).
fn gated_is_dir(link: &Path, cache: &mut ParentCache) -> bool {
    gated_is_dir_with(link, cache, &is_potentially_tcc_restricted, &stat_is_dir)
}

/// [`gated_is_dir`] with the privacy rule and the `stat` injected, so a test names its own
/// protected place and counts the follows.
fn gated_is_dir_with(
    link: &Path,
    cache: &mut ParentCache,
    restricted: &dyn Fn(&Path) -> bool,
    is_dir: &dyn Fn(&Path) -> bool,
) -> bool {
    let (Some(parent), Some(name)) = (link.parent(), link.file_name()) else {
        return false;
    };
    let start = match cache {
        Some((folder, canonical)) if folder == parent => canonical.clone(),
        _ => {
            let canonical = std::fs::canonicalize(parent).ok();
            *cache = Some((parent.to_path_buf(), canonical.clone()));
            canonical
        }
    };
    let Some(start) = start else { return false };
    let steps = VecDeque::from([Step::Name(name.to_os_string())]);
    let check = &mut |place: &Path| {
        if restricted(place) { Err(()) } else { Ok(()) }
    };
    resolve_physical(start, steps, check).is_ok_and(|target| is_dir(&target))
}

/// What a helper tells the rest of the process about itself.
struct HelperState {
    /// The link it's working on right now.
    current: Mutex<Option<PathBuf>>,
    /// A listing gave up on it: it exits as soon as its call returns.
    detached: AtomicBool,
    /// The link it was stuck on, remembered in `STUCK_LINKS` until it returns.
    culprit: Mutex<Option<PathBuf>>,
}

struct Job {
    paths: Arc<Vec<PathBuf>>,
    /// Which of `paths` to follow, in order.
    indices: Vec<usize>,
    decide: Decide,
    /// `(position in indices, answer)`, streamed as each completes.
    reply: Sender<(usize, bool)>,
}

#[derive(Clone)]
struct Helper {
    jobs: Sender<Job>,
    state: Arc<HelperState>,
}

/// The one shared helper, made on the first follow.
static HELPER: Mutex<Option<Helper>> = Mutex::new(None);
/// Helper threads a listing gave up on that haven't returned yet.
static DETACHED_LIVE: AtomicUsize = AtomicUsize::new(0);
/// Links a detached helper hung on, skipped by every listing until it returns.
static STUCK_LINKS: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Clears a detached helper's mark when its thread ends, however it ends.
struct ExitGuard(Arc<HelperState>);

impl Drop for ExitGuard {
    fn drop(&mut self) {
        if self.0.detached.load(Ordering::Acquire) {
            if let Some(culprit) = locked(&self.0.culprit).take() {
                locked(&STUCK_LINKS).remove(&culprit);
            }
            DETACHED_LIVE.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

fn helper_main(inbox: &Receiver<Job>, state: &Arc<HelperState>) {
    let _guard = ExitGuard(Arc::clone(state));
    let mut cache: ParentCache = None;
    for job in inbox {
        for (position, &index) in job.indices.iter().enumerate() {
            if state.detached.load(Ordering::Acquire) {
                return;
            }
            let path = &job.paths[index];
            *locked(&state.current) = Some(path.clone());
            let answer = job.decide.decide(path, &mut cache);
            *locked(&state.current) = None;
            if state.detached.load(Ordering::Acquire) || job.reply.send((position, answer)).is_err() {
                return;
            }
        }
    }
}

/// The shared helper, made if there's none. `None` when the detached cap is reached or the OS
/// gives no thread: nothing is followed then.
fn acquire_helper() -> Option<Helper> {
    let mut slot = locked(&HELPER);
    if let Some(helper) = slot.as_ref() {
        return Some(helper.clone());
    }
    if DETACHED_LIVE.load(Ordering::Acquire) >= MAX_DETACHED {
        return None;
    }
    let (jobs, inbox) = mpsc::channel::<Job>();
    let state = Arc::new(HelperState {
        current: Mutex::new(None),
        detached: AtomicBool::new(false),
        culprit: Mutex::new(None),
    });
    let thread_state = Arc::clone(&state);
    std::thread::Builder::new()
        .name("link-follow".to_string())
        .spawn(move || helper_main(&inbox, &thread_state))
        .ok()?;
    let helper = Helper { jobs, state };
    *slot = Some(helper.clone());
    Some(helper)
}

/// Gives `helper` up: no more jobs, and it exits once its call returns. The link it hung on
/// (`None` when it was between links) is remembered until then. Idempotent across listings
/// that waited on the same helper.
fn detach(helper: &Helper) -> Option<PathBuf> {
    let mut slot = locked(&HELPER);
    let is_current = slot.as_ref().is_some_and(|h| Arc::ptr_eq(&h.state, &helper.state));
    let stuck_on = locked(&helper.state.current).clone();
    if is_current {
        *slot = None;
        helper.state.detached.store(true, Ordering::Release);
        DETACHED_LIVE.fetch_add(1, Ordering::AcqRel);
        if let Some(link) = &stuck_on {
            *locked(&helper.state.culprit) = Some(link.clone());
            locked(&STUCK_LINKS).insert(link.clone());
        }
    }
    stuck_on
}

/// Each of `paths`' kind, by `decide`: one batch, one blocking wait per stall.
fn run(paths: &[PathBuf], decide: Decide, budget: Duration) -> Vec<bool> {
    let mut answers = vec![false; paths.len()];
    let mut todo: Vec<usize> = {
        let stuck = locked(&STUCK_LINKS);
        (0..paths.len()).filter(|&i| !stuck.contains(&paths[i])).collect()
    };
    let shared = Arc::new(paths.to_vec());
    let (mut stalls, mut attempts) = (0, 0);
    while !todo.is_empty() && attempts < 4 {
        attempts += 1;
        let Some(helper) = acquire_helper() else { break };
        let (reply, replies) = mpsc::channel();
        let job = Job {
            paths: Arc::clone(&shared),
            indices: todo.clone(),
            decide: decide.clone(),
            reply,
        };
        if helper.jobs.send(job).is_err() {
            // The helper is gone (it panicked): forget it and take a fresh one.
            let mut slot = locked(&HELPER);
            if slot.as_ref().is_some_and(|h| Arc::ptr_eq(&h.state, &helper.state)) {
                log::warn!("the link-follow helper died; starting another");
                *slot = None;
            }
            continue;
        }
        let deadline = Instant::now() + budget;
        let mut got = 0;
        while got < todo.len() {
            match replies.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok((position, answer)) => {
                    answers[todo[position]] = answer;
                    got = position + 1;
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return answers,
            }
        }
        if got == todo.len() {
            break;
        }
        // A stall: the link the helper hung on stays unfollowed, the rest goes to a fresh helper.
        let stuck_on = detach(&helper);
        stalls += 1;
        log::warn!("a link's target took over {budget:?} to answer; the link stays unfollowed");
        let skipped = usize::from(stuck_on.as_ref().is_some_and(|link| *link == paths[todo[got]]));
        todo = todo.split_off((got + skipped).min(todo.len()));
        if stalls >= MAX_STALLS {
            break;
        }
    }
    answers
}

#[cfg(test)]
#[path = "follow_test.rs"]
mod follow_test;
