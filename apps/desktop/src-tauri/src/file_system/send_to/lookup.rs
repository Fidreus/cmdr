//! A slow lookup the caller can't wait on for long: answered from a cache while its key and age
//! say it's still true, else run on its own thread and waited for at most a budget. Past the
//! budget the caller goes on without it, and the thread's answer lands in the cache for the next
//! call. At most one runs at a time, so a lookup stuck on a stalled mount holds one thread, not
//! one per right-click.
//!
//! A caller that went without can ask to hear when the running lookup lands
//! ([`Lookup::get_or_call_back`]), so a window showing "not checked yet" can read again then
//! (subscribe, don't poll).
//!
//! "Send to" finds its apps through it: each one is a LaunchServices lookup, or a `stat` of a
//! saved path that can hang on a dead mount (`file_system/DETAILS.md` § "Send to").

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::ignore_poison::IgnorePoison;

/// How long an answer stays good for its key. Nothing tells Cmdr an app was dragged into or out
/// of a folder, so this bounds how stale "isn't installed" can get (the "Open with" candidates'
/// cache has the same fallback).
const ANSWER_TTL: Duration = Duration::from_secs(30 * 60);

/// Stack for the lookup thread: LaunchServices can descend into FileProvider XPC, which a
/// small stack can't hold (`file_system/CLAUDE.md` § threading).
const THREAD_STACK_SIZE: usize = 8 * 1024 * 1024;

/// What a caller that went without asks to run once the running lookup lands.
type Landed = Box<dyn FnOnce() + Send>;

pub struct Lookup<K, T> {
    state: Arc<Mutex<State<K, T>>>,
}

struct State<K, T> {
    /// The last answer, the key it answers, and when it landed.
    answer: Option<(K, Instant, T)>,
    /// Whether a lookup is running now.
    running: bool,
    /// The callers that went without while the running lookup was out, to run when it lands.
    waiting: Vec<Landed>,
}

impl<K, T> Default for Lookup<K, T> {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                answer: None,
                running: false,
                waiting: Vec::new(),
            })),
        }
    }
}

/// Clears `running` when the lookup thread ends without landing (a panic), so one bad lookup
/// can't stop every later one. The waiting callers are dropped then: re-reading would only start
/// the same lookup again.
struct RunningGuard<K, T> {
    state: Arc<Mutex<State<K, T>>>,
    landed: bool,
}

impl<K, T> Drop for RunningGuard<K, T> {
    fn drop(&mut self) {
        if !self.landed {
            let mut state = self.state.lock_ignore_poison();
            state.running = false;
            state.waiting.clear();
        }
    }
}

impl<K, T> Lookup<K, T>
where
    K: PartialEq + Clone + Send + 'static,
    T: Clone + Send + 'static,
{
    /// The answer for `key`: the cached one while it's fresh, else `work`'s, waited for at most
    /// `budget`. `None` when `work` didn't answer in time, or when another lookup is still
    /// running: the caller goes on without, and a later call finds the answer cached.
    pub fn get(&self, key: K, budget: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        self.get_inner(key, budget, work, None)
    }

    /// [`Self::get`], and when it answers `None`, `landed` runs (on the lookup's thread) once the
    /// lookup that was running lands, so the caller can read again then. Not run when the
    /// lookup panicked.
    pub fn get_or_call_back(
        &self,
        key: K,
        budget: Duration,
        work: impl FnOnce() -> T + Send + 'static,
        landed: impl FnOnce() + Send + 'static,
    ) -> Option<T> {
        self.get_inner(key, budget, work, Some(Box::new(landed)))
    }

    fn get_inner(
        &self,
        key: K,
        budget: Duration,
        work: impl FnOnce() -> T + Send + 'static,
        landed: Option<Landed>,
    ) -> Option<T> {
        {
            let mut state = self.state.lock_ignore_poison();
            if let Some(value) = state.fresh_answer(&key) {
                return Some(value);
            }
            if state.running {
                state.waiting.extend(landed);
                return None;
            }
            state.running = true;
        }
        let (tx, rx) = mpsc::channel();
        let state = Arc::clone(&self.state);
        let thread_key = key.clone();
        let spawned = std::thread::Builder::new()
            .name("send_to_lookup".into())
            .stack_size(THREAD_STACK_SIZE)
            .spawn(move || {
                let mut guard = RunningGuard {
                    state: Arc::clone(&state),
                    landed: false,
                };
                let value = work();
                let waiting = {
                    let mut state = state.lock_ignore_poison();
                    state.answer = Some((thread_key, Instant::now(), value.clone()));
                    state.running = false;
                    guard.landed = true;
                    std::mem::take(&mut state.waiting)
                };
                // The caller may have stopped waiting; the cache has it either way.
                let _ = tx.send(value);
                for landed in waiting {
                    landed();
                }
            });
        if let Err(e) = spawned {
            log::warn!(target: "send_to", "Couldn't start a Send to lookup: {e}");
            self.state.lock_ignore_poison().running = false;
            return None;
        }
        if let Ok(value) = rx.recv_timeout(budget) {
            return Some(value);
        }
        // Past the budget. Under the lock, the lookup has either landed (and its answer is the
        // caller's) or not (and the caller waits for it), never in between.
        let mut state = self.state.lock_ignore_poison();
        if let Some(value) = state.fresh_answer(&key) {
            return Some(value);
        }
        if state.running {
            state.waiting.extend(landed);
        }
        None
    }
}

impl<K: PartialEq, T: Clone> State<K, T> {
    /// The cached answer for `key`, while it's younger than [`ANSWER_TTL`].
    fn fresh_answer(&self, key: &K) -> Option<T> {
        match &self.answer {
            Some((answered, at, value)) if answered == key && at.elapsed() < ANSWER_TTL => Some(value.clone()),
            _ => None,
        }
    }
}
