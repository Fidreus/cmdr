//! The app dying in the middle of an operation (#881): at a volume call, the volumes and the
//! ledger's log are copied as they are at that moment ([`capture`]), a new engine claims the copied
//! ledger over the copied volumes and sweeps ([`recover`]), and the crash oracle judges what's left
//! ([`check`]). The old engine runs on over the volumes it had, which nothing of the new one's
//! shares, so there's no later call to stop. `DETAILS.md`.

pub(crate) mod capture;
pub(crate) mod check;
pub(crate) mod recover;
#[cfg(test)]
mod save_run;

use capture::Keep;
use check::{CrashedStep, Launched, assert_every_crash_was_safe};

use super::program::{InterruptKind, Program, StepKind};

/// How many of an input's crash states the fuzz target judges: enough that a night looks at tens of
/// thousands, few enough that most of the night still goes to new programs.
const DRAWN: usize = 4;

/// Which crash states the fuzz target keeps for the input `data`: every one of a committed seed's,
/// which the mutant records run on, and a few drawn by the input itself for any other, so a finding
/// comes back every time its input runs.
pub(crate) fn kept_of(data: &[u8]) -> Keep {
    if super::seeds::SEEDS.iter().any(|seed| (seed.program)().encode() == data) {
        return Keep::Every;
    }
    // FNV-1a: the same in every process and on every toolchain.
    let seed = data.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    Keep::Drawn { count: DRAWN, seed }
}

/// Whether the fuzz target judges crashes in step `at` of `program`. Not everything yet: a hunt that
/// meets an open finding on every other input finds nothing else. So whole areas wait for the fixes,
/// ❌ never single failures: a move out of a zip, a step with an interrupt, and the launch after a
/// launch that died too ([`Launched::Twice`]). Findings 4 and 5 are too rare for that and stay in reach.
/// The committed seeds' replay judges them all
/// (`seeds_tests.rs`), and so does the hunt by hand (`hunt_tests.rs`).
fn is_hunted(program: &Program, at: usize) -> bool {
    let step = &program.steps[at];
    step.kind != StepKind::MoveOutOfZip && step.interrupt.kind == InterruptKind::None
}

/// The fuzz target's crash half: a finding panics.
pub(crate) fn judge_the_hunted(program: &Program, mut crashes: Vec<CrashedStep>) {
    crashes.retain(|step| is_hunted(program, step.at));
    assert_every_crash_was_safe(program.world.pair, &crashes, Launched::Once);
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod capture_tests;
#[cfg(test)]
#[path = "cells_tests.rs"]
mod cells_tests;
#[cfg(test)]
#[path = "finding_tests.rs"]
mod finding_tests;
#[cfg(test)]
#[path = "freeze_tests.rs"]
mod freeze_tests;
#[cfg(test)]
#[path = "hunt_tests.rs"]
mod hunt_tests;
#[cfg(test)]
#[path = "save_tests.rs"]
mod save_tests;
#[cfg(test)]
#[path = "seeds_tests.rs"]
mod seeds_tests;
