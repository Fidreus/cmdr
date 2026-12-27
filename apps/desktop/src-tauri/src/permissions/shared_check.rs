//! A permission check nobody waits on for long, shared by everyone who asks while it runs.
//!
//! On macOS the Full Disk Access answer comes from the OS's permission service (`tccd`), and a stuck one never
//! answers: the `open()` just hangs. Asked on the main thread, that froze Cmdr at launch with nothing on
//! screen (seen on macOS 10.15.8 after 51 days of uptime, 2026-12-25). So the check runs on a thread of its
//! own, a caller waits at most as long as it says, and a hung check costs one thread however often it's asked.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use cmdr_fs::ignore_poison::IgnorePoison;

/// How one run of the check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Running,
    Answered(bool),
    /// The thread never started, or panicked: no answer is coming.
    Lost,
}

/// One run of the check, for everyone who asked while it ran.
#[derive(Debug)]
pub(crate) struct Run {
    outcome: Mutex<Outcome>,
    ended: Condvar,
}

impl Run {
    /// The answer if it's in. Never waits, so it's safe on the main thread.
    pub(crate) fn answer_now(&self) -> Option<bool> {
        match *self.outcome.lock_ignore_poison() {
            Outcome::Answered(answer) => Some(answer),
            Outcome::Running | Outcome::Lost => None,
        }
    }

    /// The answer, waiting up to `limit` for it. ❌ Never on the main thread.
    pub(super) fn answer_within(&self, limit: Duration) -> Option<bool> {
        let outcome = self.outcome.lock_ignore_poison();
        let (outcome, _) = self
            .ended
            .wait_timeout_while(outcome, limit, |outcome| *outcome == Outcome::Running)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match *outcome {
            Outcome::Answered(answer) => Some(answer),
            Outcome::Running | Outcome::Lost => None,
        }
    }

    /// The answer, however long it takes: `None` once none is coming, and a hung check never returns.
    /// ❌ Only on a thread that may stay parked for good.
    pub(super) fn answer_whenever(&self) -> Option<bool> {
        let outcome = self.outcome.lock_ignore_poison();
        let outcome = self
            .ended
            .wait_while(outcome, |outcome| *outcome == Outcome::Running)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match *outcome {
            Outcome::Answered(answer) => Some(answer),
            Outcome::Running | Outcome::Lost => None,
        }
    }

    fn end(&self, outcome: Outcome) {
        *self.outcome.lock_ignore_poison() = outcome;
        self.ended.notify_all();
    }
}

/// Ends its run as `Lost` when the check panics, so nobody joins a run that can't finish.
struct EndsRun(Arc<Run>);

impl Drop for EndsRun {
    fn drop(&mut self) {
        if *self.0.outcome.lock_ignore_poison() == Outcome::Running {
            self.0.end(Outcome::Lost);
        }
    }
}

/// A check that runs once at a time.
pub(super) struct SharedCheck {
    check: fn() -> bool,
    latest: Mutex<Option<Arc<Run>>>,
}

impl SharedCheck {
    pub(super) const fn new(check: fn() -> bool) -> Self {
        Self {
            check,
            latest: Mutex::new(None),
        }
    }

    /// Joins the run that's under way, or starts a new one. Never waits.
    pub(super) fn start(&self) -> Arc<Run> {
        let mut latest = self.latest.lock_ignore_poison();
        if let Some(run) = latest.as_ref()
            && *run.outcome.lock_ignore_poison() == Outcome::Running
        {
            return Arc::clone(run);
        }
        let run = Arc::new(Run {
            outcome: Mutex::new(Outcome::Running),
            ended: Condvar::new(),
        });
        let check = self.check;
        let ends = EndsRun(Arc::clone(&run));
        // A refused spawn drops the closure, and `ends` with it, which ends the run as `Lost`.
        if let Err(e) = std::thread::Builder::new()
            .name("disk-access-check".into())
            .spawn(move || {
                let answer = check();
                ends.0.end(Outcome::Answered(answer));
            })
        {
            log::warn!(target: "fda_probe", "Couldn't start the disk access check: {e}");
        }
        *latest = Some(Arc::clone(&run));
        run
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SOON: Duration = Duration::from_millis(20);
    const PLENTY: Duration = Duration::from_secs(5);

    fn hangs() -> bool {
        loop {
            std::thread::park();
        }
    }

    #[test]
    fn an_answer_reaches_whoever_waits() {
        static CHECK: SharedCheck = SharedCheck::new(|| true);
        assert_eq!(CHECK.start().answer_within(PLENTY), Some(true));
    }

    /// An answer past every caller's limit still reaches the one that asked for it whenever it comes.
    #[test]
    fn a_late_answer_reaches_whoever_waits_for_it() {
        static ANSWERS: Mutex<bool> = Mutex::new(false);
        static MAY_ANSWER: Condvar = Condvar::new();
        static CHECK: SharedCheck = SharedCheck::new(|| {
            let waiting = ANSWERS.lock_ignore_poison();
            drop(MAY_ANSWER.wait_while(waiting, |answers| !*answers));
            true
        });
        let run = CHECK.start();
        assert_eq!(run.answer_within(SOON), None);
        let waits = std::thread::spawn(move || run.answer_whenever());
        *ANSWERS.lock_ignore_poison() = true;
        MAY_ANSWER.notify_all();
        assert_eq!(waits.join().expect("it ends"), Some(true));
    }

    #[test]
    fn whoever_waits_for_a_check_that_panics_hears_that_none_is_coming() {
        static CHECK: SharedCheck = SharedCheck::new(|| panic!("the check broke"));
        assert_eq!(CHECK.start().answer_whenever(), None);
    }

    /// The freeze this module is for: a check that never returns costs its callers their limit, no more.
    #[test]
    fn a_hung_check_answers_nobody_and_holds_nobody() {
        static CHECK: SharedCheck = SharedCheck::new(hangs);
        let run = CHECK.start();
        assert_eq!(run.answer_now(), None);
        assert_eq!(run.answer_within(SOON), None);
    }

    /// Onboarding polls twice a second, so a hung check must not collect a thread per poll.
    #[test]
    fn everyone_who_asks_meanwhile_shares_one_run() {
        static STARTED: AtomicUsize = AtomicUsize::new(0);
        static CHECK: SharedCheck = SharedCheck::new(|| {
            STARTED.fetch_add(1, Ordering::SeqCst);
            hangs()
        });
        let first = CHECK.start();
        for _ in 0..5 {
            assert!(Arc::ptr_eq(&first, &CHECK.start()));
        }
        assert_eq!(first.answer_within(SOON), None);
        assert!(STARTED.load(Ordering::SeqCst) <= 1);
    }

    #[test]
    fn the_next_question_after_an_answer_is_asked_afresh() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        static CHECK: SharedCheck = SharedCheck::new(|| ASKED.fetch_add(1, Ordering::SeqCst) > 0);
        assert_eq!(CHECK.start().answer_within(PLENTY), Some(false));
        assert_eq!(CHECK.start().answer_within(PLENTY), Some(true));
    }

    #[test]
    fn a_check_that_panics_ends_its_run_and_the_next_one_starts() {
        static CHECK: SharedCheck = SharedCheck::new(|| panic!("the check broke"));
        let run = CHECK.start();
        assert_eq!(run.answer_within(PLENTY), None);
        assert!(!Arc::ptr_eq(&run, &CHECK.start()));
    }
}
