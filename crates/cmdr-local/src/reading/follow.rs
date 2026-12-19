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
//! 2. **Bounds.** The whole walk and `stat` run on ONE process-wide helper thread. The helper
//!    writes its answers into the job and the listing wakes once, when the job ends (no per-link
//!    hand-off, no spinning). The listing's clock is SILENCE: a job that keeps finishing links is
//!    slow, not stalled, so only [`FOLLOW_BUDGET`] with no progress, while the helper's current
//!    call belongs to this job, is a stall. A stall detaches the helper (it exits when its call
//!    returns), gives up the one link it hung on, and re-queues the rest on a fresh helper, at
//!    most [`MAX_STALLS`] times a listing. What it hung on is remembered by MOUNT (`STUCK`: the
//!    longest mount point prefixing the link's target, else the link), so one dead mount costs
//!    one thread and no later listing asks about anything under it; links elsewhere keep
//!    resolving. A listing queued behind a helper another listing detached is re-queued, never
//!    dropped. At most [`MAX_DETACHED`] detached helpers live, so a hard-hung mount can't leak
//!    threads however often it's listed.
//!
//! A link that stays unfollowed is a link of unknown kind: the pane lists it as a link, and
//! opening it asks the target then (`entry-activation.ts`).

use std::collections::{BTreeSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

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
    pub(crate) fn kinds(&self, links: Vec<PathBuf>) -> Vec<bool> {
        run(links, Decide::Real(self.fda_pending), FOLLOW_BUDGET)
    }

    /// [`kinds`](Self::kinds) of one link.
    pub(crate) fn kind(&self, link: &Path) -> bool {
        self.kinds(vec![link.to_path_buf()]).first().copied().unwrap_or(false)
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
/// What a helper tells the rest of the process about itself.
struct HelperState {
    /// The job it's working a link of right now (`0`: none).
    current_job: AtomicU64,
    /// Which position of that job's order it's on.
    current_pos: AtomicUsize,
    /// A listing gave up on it: it exits as soon as its call returns.
    detached: AtomicBool,
    /// What it hung on (a mount, or a link), kept in `STUCK` until it returns.
    stuck_key: Mutex<Option<PathBuf>>,
}

/// A job's progress, shared by the helper that works it and the listing that waits on it. The
/// helper writes answers and counters here, so the listing wakes ONCE, at the end.
struct Shared {
    id: u64,
    paths: Arc<Vec<PathBuf>>,
    /// `answers[i]` is `paths[i]`'s kind; `false` until learned.
    answers: Arc<Vec<AtomicBool>>,
    /// Positions of the job's order that are finished: the listing's silence clock.
    done: AtomicUsize,
    /// Every position was worked.
    finished: AtomicBool,
    /// The listing moved on: a helper that reaches this job skips it.
    abandoned: AtomicBool,
}

struct Job {
    shared: Arc<Shared>,
    /// Which `paths` to follow, in order.
    order: Vec<usize>,
    decide: Decide,
    /// Dropped with the job (finished, or lost with a detached helper's queue): wakes the
    /// listing.
    _complete: Sender<()>,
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
/// What detached helpers hung on: a dead mount's mount point, or the link itself when no
/// mount names it. Every link under one is skipped without a look until its helper returns.
static STUCK: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
static NEXT_JOB: AtomicU64 = AtomicU64::new(1);
static CAP_LOGGED: AtomicBool = AtomicBool::new(false);

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Clears a detached helper's mark when its thread ends, however it ends.
struct ExitGuard(Arc<HelperState>);

impl Drop for ExitGuard {
    fn drop(&mut self) {
        if self.0.detached.load(Ordering::Acquire) {
            if let Some(key) = locked(&self.0.stuck_key).take() {
                locked(&STUCK).remove(&key);
            }
            DETACHED_LIVE.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

fn helper_main(inbox: &Receiver<Job>, state: &Arc<HelperState>) {
    let _guard = ExitGuard(Arc::clone(state));
    for job in inbox {
        // The folder's canonical path is remembered for ONE job: a retargeted ancestor link
        // must not outlive the listing that saw it.
        let mut cache: ParentCache = None;
        let shared = &job.shared;
        let mut worked_all = true;
        for (position, &index) in job.order.iter().enumerate() {
            if state.detached.load(Ordering::Acquire) || shared.abandoned.load(Ordering::Acquire) {
                worked_all = false;
                break;
            }
            state.current_pos.store(position, Ordering::Release);
            state.current_job.store(shared.id, Ordering::Release);
            let answer = job.decide.decide(&shared.paths[index], &mut cache);
            state.current_job.store(0, Ordering::Release);
            shared.answers[index].store(answer, Ordering::Release);
            shared.done.fetch_add(1, Ordering::AcqRel);
            if state.detached.load(Ordering::Acquire) {
                return;
            }
        }
        if worked_all {
            shared.finished.store(true, Ordering::Release);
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
        if !CAP_LOGGED.swap(true, Ordering::Relaxed) {
            log::warn!(
                "{MAX_DETACHED} link-follow helpers are stuck on dead mounts; links list unfollowed until one returns"
            );
        }
        return None;
    }
    let (jobs, inbox) = mpsc::channel::<Job>();
    let state = Arc::new(HelperState {
        current_job: AtomicU64::new(0),
        current_pos: AtomicUsize::new(0),
        detached: AtomicBool::new(false),
        stuck_key: Mutex::new(None),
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

/// Forgets `helper` if it's still the shared one (it died, or a listing gave up on it).
fn forget(helper: &Helper) -> bool {
    let mut slot = locked(&HELPER);
    let is_current = slot.as_ref().is_some_and(|h| Arc::ptr_eq(&h.state, &helper.state));
    if is_current {
        *slot = None;
    }
    is_current
}

/// Gives `helper` up: no more jobs, and it exits once its call returns. `key` (what it hung
/// on) stays in `STUCK` until then. Only the first listing to give up on it counts.
fn detach(helper: &Helper, key: PathBuf) {
    if forget(helper) {
        helper.state.detached.store(true, Ordering::Release);
        DETACHED_LIVE.fetch_add(1, Ordering::AcqRel);
        *locked(&helper.state.stuck_key) = Some(key.clone());
        locked(&STUCK).insert(key);
    }
}

/// The mount points a stall can be keyed by (`mounts::list`, a non-blocking table read).
fn mount_points() -> Vec<PathBuf> {
    #[allow(unused_mut, reason = "tests add their own mounts")]
    let mut mounts = crate::mounts::list().unwrap_or_default();
    #[cfg(test)]
    mounts.extend(locked(test_mounts()).iter().cloned());
    mounts
}

#[cfg(test)]
fn test_mounts() -> &'static Mutex<Vec<PathBuf>> {
    static MOUNTS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    &MOUNTS
}

/// What `link`'s target hangs with: the mount it sits on (the longest mount point that prefixes
/// its lexical target, never `/`), else the link itself. Reads the link only, never the target.
fn stuck_key(link: &Path, mounts: &[PathBuf]) -> PathBuf {
    let Ok(target) = std::fs::read_link(link) else {
        return link.to_path_buf();
    };
    let joined = if target.is_absolute() {
        target
    } else {
        link.parent().unwrap_or(Path::new("/")).join(target)
    };
    let mut lexical = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                lexical.pop();
            }
            Component::CurDir => {}
            other => lexical.push(other),
        }
    }
    mounts
        .iter()
        .filter(|mount| mount.as_path() != Path::new("/") && lexical.starts_with(mount))
        .max_by_key(|mount| mount.as_os_str().len())
        .cloned()
        .unwrap_or_else(|| link.to_path_buf())
}

/// `todo` without the links a stuck helper still holds (their mount, or themselves).
fn without_stuck(todo: Vec<usize>, paths: &[PathBuf]) -> Vec<usize> {
    let stuck = locked(&STUCK).clone();
    if stuck.is_empty() {
        return todo;
    }
    let mounts = mount_points();
    todo.into_iter()
        .filter(|&i| !stuck.contains(&stuck_key(&paths[i], &mounts)))
        .collect()
}

/// How a wait on one job ended.
enum Wait {
    /// Every position was worked.
    Finished,
    /// The job never finished and its helper is gone or given up on (queued behind a stall
    /// another listing gave up on, or a helper that died): re-queue the rest.
    Lost,
    /// The helper sat on one of this job's links for a whole budget.
    Stalled,
}

/// Waits for `shared`'s job. The clock is SILENCE: a job that keeps finishing links is slow,
/// not stalled, so only a whole budget with no progress counts, and only when the helper's
/// current call belongs to this job.
fn wait(shared: &Shared, helper: &Helper, complete: &Receiver<()>, budget: Duration) -> Wait {
    let mut last_done = 0;
    loop {
        match complete.recv_timeout(budget) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                return if shared.finished.load(Ordering::Acquire) {
                    Wait::Finished
                } else {
                    Wait::Lost
                };
            }
            Err(RecvTimeoutError::Timeout) => {
                let done = shared.done.load(Ordering::Acquire);
                if done != last_done {
                    last_done = done;
                } else if helper.state.current_job.load(Ordering::Acquire) == shared.id {
                    return Wait::Stalled;
                } else if helper.state.detached.load(Ordering::Acquire) {
                    return Wait::Lost;
                }
            }
        }
    }
}

/// Each of `paths`' kind, by `decide`: one job on the shared helper, one wake when it ends.
fn run(paths: Vec<PathBuf>, decide: Decide, budget: Duration) -> Vec<bool> {
    let count = paths.len();
    let paths = Arc::new(paths);
    let answers: Arc<Vec<AtomicBool>> = Arc::new((0..count).map(|_| AtomicBool::new(false)).collect());
    let mut todo = without_stuck((0..count).collect(), &paths);
    let (mut stalls, mut attempts) = (0, 0);
    while !todo.is_empty() && attempts < 6 {
        attempts += 1;
        let Some(helper) = acquire_helper() else { break };
        let (complete, wake) = mpsc::channel();
        let shared = Arc::new(Shared {
            id: NEXT_JOB.fetch_add(1, Ordering::Relaxed),
            paths: Arc::clone(&paths),
            answers: Arc::clone(&answers),
            done: AtomicUsize::new(0),
            finished: AtomicBool::new(false),
            abandoned: AtomicBool::new(false),
        });
        let job = Job {
            shared: Arc::clone(&shared),
            order: todo.clone(),
            decide: decide.clone(),
            _complete: complete,
        };
        if helper.jobs.send(job).is_err() {
            log::warn!("the link-follow helper died; starting another");
            forget(&helper);
            continue;
        }
        match wait(&shared, &helper, &wake, budget) {
            Wait::Finished => break,
            Wait::Lost => {
                shared.abandoned.store(true, Ordering::Release);
                let from = shared.done.load(Ordering::Acquire).min(todo.len());
                todo = without_stuck(todo.split_off(from), &paths);
            }
            Wait::Stalled => {
                shared.abandoned.store(true, Ordering::Release);
                let position = helper
                    .state
                    .current_pos
                    .load(Ordering::Acquire)
                    .min(todo.len().saturating_sub(1));
                let culprit = &paths[todo[position]];
                log::warn!("a link's target took over {budget:?} to answer; its mount stays unfollowed until it does");
                detach(&helper, stuck_key(culprit, &mount_points()));
                stalls += 1;
                todo = without_stuck(todo.split_off((position + 1).min(todo.len())), &paths);
                if stalls >= MAX_STALLS {
                    break;
                }
            }
        }
    }
    answers.iter().map(|answer| answer.load(Ordering::Acquire)).collect()
}

#[cfg(test)]
#[path = "follow_test.rs"]
mod follow_test;
