//! The long hunt over random programs, stopped at every crash point, and the replay of one, both by
//! hand only: each does nothing until its environment variable is set. Commands:
//! `DETAILS.md` § "Hunting".

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use super::check::{Failure, Launched, Looked};
use super::seeds_tests::failing;
use crate::fuzzing::program::{HEADER_LEN, Program, STEP_LEN};
use crate::fuzzing::shrink::{failure_key, shrink};
use crate::fuzzing::world::SplitMix;
use crate::types::ConflictResolution;

/// What tells one kind of failure from another: the rule, the step's kind, and whether it took a
/// second crash, with what that one left of the ledger.
fn kind_of(program: &Program, failure: &Failure) -> String {
    let step = program.steps.get(failure.step).map(|step| step.kind);
    let left = failure.at.rsplit(' ').next().unwrap_or_default();
    let launch = if failure.in_the_sweep {
        format!(", in the sweep, ledger {left}")
    } else {
        String::new()
    };
    format!("{}, {step:?}{launch}", failure_key(&failure.message))
}

/// `program`'s failures, `None` where the step oracle turned the run itself down: that's the plain
/// hunt's to find.
fn failures(program: &Program) -> Option<(Vec<Failure>, Looked)> {
    catch_unwind(AssertUnwindSafe(|| failing(program, Launched::Twice))).ok()
}

fn hex_of(program: &Program) -> String {
    program.encode().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// One to three random steps. Every other step answers its clashes with Replace, one by one: the only
/// way a file takes a folder's place, which random bits draw too seldom.
fn random_program(rng: &mut SplitMix) -> Program {
    let steps = 1 + usize::try_from(rng.below(3)).expect("small");
    let bytes: Vec<u8> = (0..HEADER_LEN + STEP_LEN * steps).map(|_| rng.byte()).collect();
    let mut program = Program::decode(&bytes);
    for step in &mut program.steps {
        if rng.below(2) == 0 {
            step.policy = ConflictResolution::Stop;
            step.answer = ConflictResolution::Overwrite;
        }
    }
    program
}

/// Runs random programs for `CMDR_SEQ_CRASH_HUNT=<generator seed>:<seconds>`, and prints how much it
/// looked at and the shortest program of each kind of failure. Two hunts at once take two seeds.
#[test]
#[allow(clippy::print_stdout, reason = "a hand-run cell prints what it found")]
fn hunt_as_long_as_cmdr_seq_crash_hunt_says() {
    let Some(asked) = std::env::var_os("CMDR_SEQ_CRASH_HUNT") else {
        return;
    };
    let asked = asked.into_string().expect("text");
    let (seed, seconds) = asked.split_once(':').expect("<generator seed>:<seconds>");
    let mut rng = SplitMix::new(seed.parse().expect("a number"));
    let until = Instant::now() + Duration::from_secs(seconds.parse().expect("a number"));
    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut kinds: BTreeMap<String, (usize, Program)> = BTreeMap::new();
    let (mut programs, mut turned_down, mut all) = (0, 0, Looked::default());
    while Instant::now() < until {
        let program = random_program(&mut rng);
        programs += 1;
        let Some((failures, looked)) = failures(&program) else {
            turned_down += 1;
            println!("turned down by the step oracle: {}", hex_of(&program));
            continue;
        };
        all.states += looked.states;
        all.sweeps += looked.sweeps;
        all.second_sweeps += looked.second_sweeps;
        for failure in &failures {
            let (count, shortest) = kinds.entry(kind_of(&program, failure)).or_insert((0, program.clone()));
            *count += 1;
            if program.steps.len() < shortest.steps.len() {
                *shortest = program.clone();
            }
        }
    }
    println!("programs: {programs}, by the step oracle turned down: {turned_down}, {all:?}");
    // Before the shrinking, which takes longer than the hunt where there's much to shrink.
    for (kind, (count, program)) in &kinds {
        println!("{count} x {kind}: {}", hex_of(program));
    }
    for (kind, (_, program)) in &kinds {
        let fails = |program: &Program| {
            let mut found = failures(program)?.0.into_iter();
            found
                .find(|failure| kind_of(program, failure) == *kind)
                .map(|failure| failure.message)
        };
        let shrunk = shrink(program, &fails).expect("it failed a moment ago");
        println!("{kind}, shrunk\n  {} {:?}", hex_of(&shrunk.program), shrunk.program);
    }
    std::panic::set_hook(quiet);
}

/// Prints every failure of the program `CMDR_SEQ_CRASH_REPLAY` spells in hex.
#[test]
#[allow(clippy::print_stdout, reason = "a hand-run cell prints the program it replays")]
fn replay_the_program_named_by_cmdr_seq_crash_replay() {
    let Some(hex) = std::env::var_os("CMDR_SEQ_CRASH_REPLAY") else {
        return;
    };
    let hex = hex.into_string().expect("hex is text");
    let bytes: Vec<u8> = (0..hex.len() / 2)
        .map(|at| u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).expect("hex"))
        .collect();
    let program = Program::decode(&bytes);
    let (failures, looked) = failing(&program, Launched::Twice);
    println!("{program:?}{looked:?}");
    for failure in failures {
        println!("{}\n{}\n", failure.at, failure.message);
    }
}
