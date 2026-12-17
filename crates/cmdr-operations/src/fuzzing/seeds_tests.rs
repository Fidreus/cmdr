//! The committed corpus: each seed file is its listed program's bytes, every
//! seed replays clean on every land (eight shards, verdicts only), each
//! reaches the routes it names, and together they name every route.

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use super::{SEED_DIR, SEEDS, Seed, file_name};
use crate::fuzzing::program::{MAX_INPUT_LEN, Program};
use crate::fuzzing::routes::{self, Route};
use crate::fuzzing::run::{InterruptFate, Ran, StepOutcome, run_program};

/// The cap on committed seeds, which keeps every shard inside nextest's 8 s.
const MAX_SEEDS: usize = 64;
/// The replay's shards: one `#[test]` each, so they run side by side.
const SHARDS: usize = 8;

fn seed_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(SEED_DIR)
}

/// What every run must show, whatever the program: every call on the
/// runtime, and the shared fallback runtime never built (`run.rs` asserts
/// the settles and the oracle itself).
pub(crate) fn assert_ran_clean(name: &str, ran: &Ran) {
    assert!(
        ran.off_runtime.is_empty(),
        "{name}: calls off the runtime: {:?}",
        ran.off_runtime
    );
    assert!(
        !cmdr_fs::volume::host::runtime::fallback_runtime_built(),
        "{name}: something built the shared fallback runtime"
    );
}

/// Every committed seed file is `encode` of the program listed under its
/// name, and nothing else is in the folder. With `CMDR_SEQ_WRITE_SEEDS=1`, it
/// writes them first (a format change regenerates every seed in one run).
#[test]
fn every_seed_file_is_its_listed_program() {
    let dir = seed_dir();
    if std::env::var_os("CMDR_SEQ_WRITE_SEEDS").is_some_and(|value| value == "1") {
        std::fs::create_dir_all(&dir).expect("the seed folder");
        for entry in std::fs::read_dir(&dir).expect("the seed folder lists") {
            std::fs::remove_file(entry.expect("an entry").path()).expect("a stale seed goes");
        }
        for seed in SEEDS {
            std::fs::write(dir.join(file_name(seed)), (seed.program)().encode()).expect("a seed writes");
        }
    }
    assert!(
        SEEDS.len() <= MAX_SEEDS,
        "{} seeds, past the cap of {MAX_SEEDS}",
        SEEDS.len()
    );
    let listed: BTreeSet<String> = SEEDS.iter().map(file_name).collect();
    assert_eq!(listed.len(), SEEDS.len(), "two seeds share a file name");
    let committed: BTreeSet<String> = std::fs::read_dir(&dir)
        .expect("fuzz/seeds/write_sequences lists (CMDR_SEQ_WRITE_SEEDS=1 writes it)")
        .map(|entry| entry.expect("an entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        committed, listed,
        "the committed seeds aren't the listed ones: rerun with CMDR_SEQ_WRITE_SEEDS=1"
    );
    for seed in SEEDS {
        let bytes = std::fs::read(dir.join(file_name(seed))).expect("a committed seed reads");
        let program = (seed.program)();
        assert_eq!(
            bytes,
            program.encode(),
            "{}: rerun with CMDR_SEQ_WRITE_SEEDS=1",
            seed.name
        );
        assert!(bytes.len() <= MAX_INPUT_LEN, "{}", seed.name);
        assert_eq!(Program::decode(&bytes), program, "{}: doesn't round-trip", seed.name);
    }
}

/// Runs one seed from its committed bytes and holds it to everything a
/// seed promises: clean, every step acted (but the one it names as refused,
/// which refuses), every drawn interrupt fired, and
/// every route it names reached (read from its trace).
fn replay(seed: &Seed) {
    let bytes = std::fs::read(seed_dir().join(file_name(seed))).expect("a committed seed reads");
    let program = Program::decode(&bytes);
    let ran = run_program(&program);
    assert_ran_clean(seed.name, &ran);
    for (at, step) in ran.steps.iter().enumerate() {
        let refuses = seed.refused_at == Some(at);
        match &step.outcome {
            StepOutcome::Refused(_) if refuses => {}
            _ if refuses => panic!("{}: step {at} should refuse: {step:?}\n{program:?}", seed.name),
            StepOutcome::Refused(refusal) => panic!("{}: step {at} refused: {refusal:?}\n{program:?}", seed.name),
            StepOutcome::NothingToDo => panic!("{}: step {at} did nothing: {step:?}\n{program:?}", seed.name),
            StepOutcome::Settled | StepOutcome::Touched | StepOutcome::Undone => {}
        }
        assert_ne!(
            step.interrupt,
            InterruptFate::NeverFired,
            "{}: step {at}'s interrupt went dead",
            seed.name
        );
    }
    let reached = routes::reached(&program, &ran);
    let missed: Vec<&Route> = seed.routes.iter().filter(|route| !reached.contains(route)).collect();
    assert!(
        missed.is_empty(),
        "{}: reached {reached:?}, not {missed:?}\n{program:?}",
        seed.name
    );
}

/// The shard's seeds twice each, then all of them again in reverse, as the
/// fuzz lane runs inputs one after another in one process: state a seed
/// leaves can't change the next one's verdict.
fn replay_shard(shard: usize) {
    let seeds: Vec<&Seed> = SEEDS.iter().skip(shard).step_by(SHARDS).collect();
    for seed in &seeds {
        replay(seed);
        replay(seed);
    }
    for seed in seeds.iter().rev() {
        replay(seed);
    }
}

macro_rules! shards {
    ($($name:ident = $shard:expr),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                replay_shard($shard);
            }
        )*
    };
}

shards!(
    replay_shard_0 = 0,
    replay_shard_1 = 1,
    replay_shard_2 = 2,
    replay_shard_3 = 3,
    replay_shard_4 = 4,
    replay_shard_5 = 5,
    replay_shard_6 = 6,
    replay_shard_7 = 7,
);

/// Together the seeds name every route the engine picks, so the per-land
/// replay witnesses each one.
#[test]
fn the_seeds_name_every_route() {
    let named: BTreeSet<Route> = SEEDS.iter().flat_map(|seed| seed.routes.iter().copied()).collect();
    let missing: Vec<Route> = Route::ALL.into_iter().filter(|route| !named.contains(route)).collect();
    assert!(missing.is_empty(), "no seed names {missing:?}");
}

/// Replays every input in the folder `CMDR_SEQ_WITNESS_DIR` names (a grown
/// corpus) and prints each route none of them reached, plus every input that
/// fails with its message's first line (the clause, so a mutant's catching
/// seeds read off it). With the variable unset it does nothing.
#[test]
#[allow(clippy::print_stdout, reason = "a hand-run cell prints the routes a corpus missed")]
fn print_the_routes_a_corpus_never_reached() {
    let Some(dir) = std::env::var_os("CMDR_SEQ_WITNESS_DIR") else {
        return;
    };
    let mut reached = BTreeSet::new();
    let (mut inputs, mut failed) = (0, 0);
    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("CMDR_SEQ_WITNESS_DIR lists")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    paths.sort();
    for path in paths {
        let program = Program::decode(&std::fs::read(&path).expect("an input reads"));
        inputs += 1;
        match catch_unwind(AssertUnwindSafe(|| run_program(&program))) {
            Ok(ran) => reached.extend(routes::reached(&program, &ran)),
            Err(panic) => {
                failed += 1;
                let message = panic
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| panic.downcast_ref::<&str>().copied())
                    .unwrap_or("a panic with no message");
                let first_line = message.lines().next().unwrap_or_default();
                println!(
                    "fails (shrink it with CMDR_SEQ_SHRINK): {}\n  {first_line}",
                    path.display()
                );
            }
        }
    }
    std::panic::set_hook(quiet);
    let unreached: Vec<Route> = Route::ALL
        .into_iter()
        .filter(|route| !reached.contains(route))
        .collect();
    println!("inputs: {inputs}, failing: {failed}; routes never reached: {unreached:?}");
}
