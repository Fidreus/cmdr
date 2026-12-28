//! The committed seeds, each stopped at every state the app could die in, on every land.

use super::capture::Keep;
use super::check::{Failure, Launched, Looked, failures};
use crate::fuzzing::program::Program;
use crate::fuzzing::run::run_program_keeping_crashes;
use crate::fuzzing::seeds::{SEEDS, Seed};

/// The shards: one `#[test]` each, so they run side by side. Twice the plain replay's, since a crash
/// point costs a launch or two, and a Windows runner takes several times a laptop's time for each.
const SHARDS: usize = 16;

/// The seeds that meet an open finding (`finding_tests.rs`), and at how many crash points.
/// ❗ Exactly these, so a new failure in one of them is red, and so is the day a fix lands. A number
/// moves when the engine makes more or fewer changes in the step: read each failure the replay lists
/// before writing the new one down, ❌ never raise one to get green.
const OPEN: &[(&str, usize)] = &[
    ("an Overwrite onto SFTP swaps the original through an aside", 16),
    ("a move out of a zip extracts, then rewrites the zip without it", 2),
    (
        "a zip edit whose landing after the aside is refused puts the original back",
        3,
    ),
    ("an OverwriteOlder copy replaces the older files and skips the rest", 16),
    ("a move into a zip whose source the gone session keeps says so", 8),
    (
        "a move out of a zip whose refused swap meets a blip takes its temp away",
        4,
    ),
    (
        "a move into a zip whose session goes mid-swap keeps its dest-only entries at the named aside",
        22,
    ),
    (
        "a cross-type overwrite whose aside the share cant classify keeps it for the next sweep",
        17,
    ),
    (
        "a move out of a zip whose session goes mid-swap keeps its skipped entries at the named aside",
        5,
    ),
    ("a rescued file the next step moves keeps its name and its bytes", 7),
    (
        "an overwrite of a folder from a zip whose session blips names the folder at its aside",
        15,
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
    let open = open.map_or(0, |(_, points)| *points);
    let points: Vec<String> = failures
        .iter()
        .map(|failure| {
            let rule = failure.message.lines().next().unwrap_or_default();
            format!("  {}\n    {rule}", failure.at)
        })
        .collect();
    (points.len() != open).then(|| {
        format!(
            "{}: {} crash points break a rule, and {open} are known\n{}",
            seed.name,
            points.len(),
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
    for (name, points) in OPEN {
        assert!(SEEDS.iter().any(|seed| seed.name == *name), "{name} is no seed");
        assert!(*points > 0, "{name}: nothing fails, so take it off the list");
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
