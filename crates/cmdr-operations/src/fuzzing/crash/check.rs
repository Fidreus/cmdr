//! Judges the crash states of one step: each through a launch of its own, once with every queued
//! ledger line on disk and once without the last ones, and, where that launch had something to
//! settle, once more for every state it could have died in itself.

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::capture::{CrashState, Landing, LedgerLeft};
use super::recover::{Launches, MayDie, Swept};
use crate::fuzzing::personality::Pair;
use crate::fuzzing::scripted_volume::Side;
use crate::fuzzing::world::SIDE_B_ID;
use crate::in_flight_temps::{Recorded, recorded_in};
use crate::transfer::volume::{Crash, CrashedAct, KeptNotice, Snapshot, assert_crash_was_safe};

/// One step's crash states, with what they're judged by.
#[derive(Debug)]
pub(crate) struct CrashedStep {
    /// The step's index in its program.
    pub(crate) at: usize,
    pub(crate) before: Snapshot,
    /// The first call (within the step) by which a file somebody else put there meanwhile is in
    /// [`Self::before`], and the snapshot without it.
    pub(crate) without_the_newcomer: Option<(usize, Snapshot)>,
    pub(crate) undone: Undone,
    pub(crate) act: CrashedAct,
    pub(crate) states: Vec<CrashState>,
}

/// What a step's rollback can't bring back: a file the person let be replaced, once the new one had
/// its name. The rollback they asked for then takes the new one away, crash or no crash
/// (`../../transfer/volume/DETAILS.md` § "Overwrite isn't reversible").
// DEFAULT-OK: a step nobody rolled back.
#[derive(Clone, Debug, Default)]
pub(crate) struct Undone {
    /// The first call (within the step) by which the rollback was asked for.
    pub(crate) from: usize,
    /// Every file that got its name in the step, each with its volume's id.
    pub(crate) landings: Vec<(String, Landing)>,
}

impl Undone {
    /// The new files that had their names when the app died at `call`, once the rollback was asked
    /// for. ❗ Not where the file that was there before has its name back: from then on it counts
    /// like any other.
    fn by(&self, call: usize) -> BTreeSet<(String, String)> {
        let mut new = BTreeSet::new();
        if call < self.from {
            return new;
        }
        for (volume, landing) in self.landings.iter().filter(|(_, landing)| landing.call <= call) {
            let name = (volume.clone(), landing.path.wire().into_owned());
            match landing.is_back {
                true => new.remove(&name),
                false => new.insert(name),
            };
        }
        new
    }
}

/// One crash the rules turned down.
#[derive(Clone, Debug)]
pub(crate) struct Failure {
    /// The step's index in its program.
    #[cfg_attr(not(test), expect(dead_code, reason = "the hand-run hunt sorts by it"))]
    pub(crate) step: usize,
    /// It took a second crash, in the launch after the first.
    #[cfg_attr(not(test), expect(dead_code, reason = "the hand-run hunt sorts by it"))]
    pub(crate) in_the_sweep: bool,
    /// Where the app died: the step, the call, and what was left of the ledger.
    pub(crate) at: String,
    /// The rule's message.
    pub(crate) message: String,
}

/// Which launches a check judges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Launched {
    /// The one after the crash.
    Once,
    /// That one, and, for every state it could have died in while it settled something, one more.
    Twice,
}

/// How much one check looked at.
// DEFAULT-OK: nothing looked at yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Looked {
    /// Crash states of the operation.
    pub(crate) states: usize,
    /// Launches that had something to settle.
    pub(crate) sweeps: usize,
    /// Launches after a launch that died while it settled.
    pub(crate) second_sweeps: usize,
}

/// Judges every state of `steps` and answers each failure.
pub(crate) fn failures(pair: Pair, steps: &[CrashedStep], launched: Launched) -> (Vec<Failure>, Looked) {
    let mut found = Vec::new();
    let mut looked = Looked::default();
    if steps.iter().all(|step| step.states.is_empty()) {
        return (found, looked);
    }
    let checker = Checker {
        launches: Launches::new(),
        pair,
        launched,
    };
    for step in steps {
        for state in &step.states {
            looked.states += 1;
            for (left, ledger) in state.ledgers() {
                checker.judge(step, state, (left, ledger), &mut found, &mut looked);
            }
        }
    }
    (found, looked)
}

/// [`failures`], as a panic with the first one's message.
pub(crate) fn assert_every_crash_was_safe(pair: Pair, steps: &[CrashedStep], launched: Launched) -> Looked {
    let (failures, looked) = failures(pair, steps, launched);
    if let Some(first) = failures.first() {
        panic!("{}", first.message);
    }
    looked
}

/// What the volumes a launch left are held against.
struct Judged<'a> {
    before: &'a Snapshot,
    act: &'a CrashedAct,
    undone: &'a BTreeSet<(String, String)>,
}

struct Checker {
    launches: Launches,
    pair: Pair,
    launched: Launched,
}

impl Checker {
    fn judge(
        &self,
        step: &CrashedStep,
        state: &CrashState,
        (left, ledger): (LedgerLeft, &[u8]),
        found: &mut Vec<Failure>,
        looked: &mut Looked,
    ) {
        let before = match &step.without_the_newcomer {
            Some((from, without)) if state.point.call < *from => without,
            _ => &step.before,
        };
        let never_written = lost_temps(state, left);
        let undone = step.undone.by(state.point.call);
        let judged = Judged {
            before,
            act: &step.act,
            undone: &undone,
        };
        let at = format!("step {}, {}, ledger {left:?}", step.at, state.point);
        // A ledger with nothing in it has nothing to sweep: the volumes stay as the crash left them.
        if recorded_in(ledger).is_empty() {
            let swept = Swept {
                after: self.launches.snapshot(self.pair, &state.stores),
                notices: Vec::new(),
                recorded: Vec::new(),
                states: Vec::new(),
            };
            found.extend(self.failure(step.at, &judged, &swept, &state.told, &never_written, at));
            return;
        }
        looked.sweeps += 1;
        let may_die = match self.launched {
            Launched::Once => MayDie::No,
            Launched::Twice => MayDie::Yes,
        };
        let swept = self.launches.launch(self.pair, &state.stores, ledger, may_die);
        found.extend(self.failure(step.at, &judged, &swept, &state.told, &never_written, at.clone()));
        for second in &swept.states {
            let mut told = state.told.clone();
            told.extend(second.told.iter().cloned());
            for (left, ledger) in second.ledgers() {
                looked.second_sweeps += 1;
                let mut never_written = never_written.clone();
                never_written.extend(lost_temps(second, left));
                let at = format!("{at}, then in the sweep: {}, ledger {left:?}", second.point);
                let swept = self.launches.launch(self.pair, &second.stores, ledger, MayDie::No);
                let failure = self.failure(step.at, &judged, &swept, &told, &never_written, at);
                found.extend(failure.map(|failure| Failure {
                    in_the_sweep: true,
                    ..failure
                }));
            }
        }
    }

    /// What the rules say to the volumes a launch left, `None` for nothing.
    fn failure(
        &self,
        step: usize,
        judged: &Judged<'_>,
        swept: &Swept,
        told: &[KeptNotice],
        never_written: &[Recorded],
        at: String,
    ) -> Option<Failure> {
        let mut notices = told.to_vec();
        notices.extend(swept.notices.iter().cloned());
        let is_explained = |volume: &str, path: &str| self.is_explained(swept, never_written, volume, path);
        let crash = Crash {
            before: judged.before,
            after: &swept.after,
            act: judged.act,
            undone: judged.undone,
            notices: &notices,
            is_explained: &is_explained,
            at: at.clone(),
        };
        let panic = catch_unwind(AssertUnwindSafe(|| assert_crash_was_safe(&crash))).err()?;
        match panic.downcast::<String>() {
            Ok(message) => Some(Failure {
                step,
                in_the_sweep: false,
                at,
                message: *message,
            }),
            Err(other) => std::panic::resume_unwind(other),
        }
    }

    /// Two things explain a scratch name after the sweep, and no third: its record waits in the
    /// ledger because the volume turns down what would settle it (a temp's only ever a removal), or it's a temp whose record was among the
    /// lines the crash cost (`in_flight_log_writer.rs` § "What it costs, and only for a temp").
    fn is_explained(&self, swept: &Swept, never_written: &[Recorded], volume: &str, path: &str) -> bool {
        let names = |record: &&Recorded| record.volume == volume && record.path == path;
        let waits = |record: &Recorded| names(&record) && self.refuses(volume, record.is_temp);
        swept.recorded.iter().any(waits) || never_written.iter().any(|record| names(&record) && record.is_temp)
    }

    fn refuses(&self, volume: &str, removals_only: bool) -> bool {
        let side = if volume == SIDE_B_ID { Side::B } else { Side::A };
        let personality = self.pair.personality(side);
        personality.deletes_fail() || (personality.renames_fail() && !removals_only)
    }
}

/// The records the queue's lines would have added, where the crash cost them.
fn lost_temps(state: &CrashState, left: LedgerLeft) -> Vec<Recorded> {
    if left == LedgerLeft::Whole {
        return Vec::new();
    }
    let kept = recorded_in(&state.ledger.without_the_queue);
    let mut lost = recorded_in(&state.ledger.whole);
    lost.retain(|record| !kept.contains(record));
    lost
}

#[cfg(test)]
mod tests {
    use cmdr_fs::app_path;

    use super::*;

    /// A rollback excuses a replaced file only while the new one has its name.
    #[test]
    fn a_file_that_is_back_at_its_name_is_not_one_the_rollback_took_away() {
        let landing = |call, is_back| {
            let path = app_path!("/one.txt").to_owned();
            let side = Side::B;
            let landing = Landing {
                call,
                side,
                path,
                is_back,
            };
            (SIDE_B_ID.to_owned(), landing)
        };
        let undone = Undone {
            from: 4,
            landings: vec![landing(2, false), landing(6, true), landing(9, false)],
        };
        let excused = |call| !undone.by(call).is_empty();
        assert!(!excused(3), "nobody asked for a rollback yet");
        assert!(excused(4) && excused(5));
        assert!(!excused(6) && !excused(8), "the first one is back");
        assert!(excused(9));
    }
}
