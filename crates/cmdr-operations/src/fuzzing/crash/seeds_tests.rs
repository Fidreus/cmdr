//! The committed seeds, each stopped at every state the app could die in, on every land.

use std::collections::BTreeMap;

use super::capture::Keep;
use super::check::{Failure, Launched, Looked, failures};
use crate::fuzzing::program::Program;
use crate::fuzzing::run::run_program_keeping_crashes;
use crate::fuzzing::seeds::{SEEDS, Seed};
use crate::fuzzing::shrink::failure_key;
use crate::transfer::volume::messages::{self, CRASH_LEFT_SCRATCH, CRASH_UNREPORTED};

/// The shards: one `#[test]` each, so they run side by side. Twice the plain replay's, since a crash
/// point costs a launch or two, and a Windows runner takes several times a laptop's time for each.
const SHARDS: usize = 16;

/// The seeds that meet an open finding (`finding_tests.rs`), and at how many crash points each rule
/// turns them down. ❗ Exactly these, so a new failure in one of them is red, and so is the day a fix
/// lands. A number moves when the engine makes more or fewer changes in the step: read each failure
/// the replay lists before writing the new one down, ❌ never raise one to get green.
const OPEN: &[(&str, &[(&str, usize)])] = &[
    (
        "an Overwrite onto SFTP swaps the original through an aside",
        &[(CRASH_LEFT_SCRATCH, 10), (CRASH_UNREPORTED, 6)],
    ),
    (
        "a move out of a zip extracts, then rewrites the zip without it",
        &[(CRASH_LEFT_SCRATCH, 2)],
    ),
    (
        "a zip edit whose landing after the aside is refused puts the original back",
        &[(CRASH_UNREPORTED, 3)],
    ),
    (
        "an OverwriteOlder copy replaces the older files and skips the rest",
        &[(CRASH_LEFT_SCRATCH, 10), (CRASH_UNREPORTED, 6)],
    ),
    (
        "a move into a zip whose source the gone session keeps says so",
        &[(CRASH_LEFT_SCRATCH, 5), (CRASH_UNREPORTED, 3)],
    ),
    (
        "a move out of a zip whose refused swap meets a blip takes its temp away",
        &[(CRASH_LEFT_SCRATCH, 4)],
    ),
    (
        "a move into a zip whose session goes mid-swap keeps its dest-only entries at the named aside",
        &[(CRASH_LEFT_SCRATCH, 16), (CRASH_UNREPORTED, 6)],
    ),
    (
        "a cross-type overwrite whose aside the share cant classify keeps it for the next sweep",
        &[(CRASH_LEFT_SCRATCH, 5), (CRASH_UNREPORTED, 12)],
    ),
    (
        "a move out of a zip whose session goes mid-swap keeps its skipped entries at the named aside",
        &[(CRASH_LEFT_SCRATCH, 2), (CRASH_UNREPORTED, 3)],
    ),
    (
        "a rescued file the next step moves keeps its name and its bytes",
        &[(CRASH_UNREPORTED, 7)],
    ),
    (
        "an overwrite of a folder from a zip whose session blips names the folder at its aside",
        &[(CRASH_UNREPORTED, 15)],
    ),
];

/// Every crash point of `program` the rules turn down.
pub(super) fn failing(program: &Program, launched: Launched) -> (Vec<Failure>, Looked) {
    let ran = run_program_keeping_crashes(program, Keep::Every);
    failures(program.world.pair, &ran.crashes, launched)
}

/// What's wrong with `seed`'s crash points, `None` where they're as listed.
fn wrong_with(seed: &Seed) -> Option<String> {
    let (failures, looked) = failing(&(seed.program)(), Launched::Twice);
    // A step that makes no volume call has no crash point, and no seed is all such steps.
    assert!(looked.states > 0, "{}: no crash point", seed.name);
    let open = OPEN.iter().find(|(name, _)| *name == seed.name);
    let open: BTreeMap<&str, usize> = open.map_or_else(BTreeMap::new, |(_, rules)| rules.iter().copied().collect());
    let mut broken = BTreeMap::new();
    for failure in &failures {
        *broken.entry(failure_key(&failure.message)).or_insert(0) += 1;
    }
    let points: Vec<String> = failures
        .iter()
        .map(|failure| {
            let rule = failure.message.lines().next().unwrap_or_default();
            format!("  {}\n    {rule}", failure.at)
        })
        .collect();
    (broken != open).then(|| {
        format!(
            "{}: crash points break rules: {broken:?}, and these are known: {open:?}\n{}",
            seed.name,
            points.join("\n")
        )
    })
}

fn crash_shard(shard: usize) {
    let seeds = SEEDS.iter().skip(shard).step_by(SHARDS);
    let wrong: Vec<String> = seeds.filter_map(wrong_with).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

macro_rules! shards {
    ($($name:ident = $shard:expr),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                crash_shard($shard);
            }
        )*
    };
}

shards!(
    crash_shard_0 = 0,
    crash_shard_1 = 1,
    crash_shard_2 = 2,
    crash_shard_3 = 3,
    crash_shard_4 = 4,
    crash_shard_5 = 5,
    crash_shard_6 = 6,
    crash_shard_7 = 7,
    crash_shard_8 = 8,
    crash_shard_9 = 9,
    crash_shard_10 = 10,
    crash_shard_11 = 11,
    crash_shard_12 = 12,
    crash_shard_13 = 13,
    crash_shard_14 = 14,
    crash_shard_15 = 15,
);

#[test]
fn every_open_seed_is_a_seed() {
    for (name, rules) in OPEN {
        assert!(SEEDS.iter().any(|seed| seed.name == *name), "{name} is no seed");
        assert!(!rules.is_empty(), "{name}: nothing fails, so take it off the list");
        for (rule, points) in *rules {
            assert!(messages::ALL.contains(rule) && *points > 0, "{name}: {rule}, {points}");
        }
    }
}

/// The fuzz target draws the same few crash states each time it runs an input, and judges a committed
/// seed's every one.
#[test]
fn the_target_draws_the_same_states_for_one_input() {
    let points = |data: &[u8]| -> Vec<String> {
        let ran = run_program_keeping_crashes(&Program::decode(data), super::kept_of(data));
        let states = ran.crashes.iter().flat_map(|step| &step.states);
        states.map(|state| state.point.to_string()).collect()
    };
    let seed = SEEDS[1].program;
    let listed = seed().encode();
    let all = points(&listed);
    // Another input for the same program: what's past the last step is ignored.
    let other = [listed.as_slice(), &[0xff]].concat();
    assert_eq!(Program::decode(&other), seed());
    let drawn = points(&other);
    assert!(all.len() > drawn.len(), "{all:?}");
    assert_eq!(drawn.len(), 4);
    assert!(drawn.iter().all(|point| all.contains(point)));
    assert_eq!(drawn, points(&other));
}
