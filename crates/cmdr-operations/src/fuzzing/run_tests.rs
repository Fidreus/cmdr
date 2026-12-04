//! A program runs end to end and settles, on the runtime it was given, and
//! every listed seed reaches the route it names.

use super::{InterruptFate, Ran, StepOutcome, canonical, run_program};
use crate::fuzzing::program::Program;
use crate::fuzzing::seeds::{SEEDS, Witness};

#[test]
fn canonical_names_each_uuid_by_its_first_sighting() {
    let mut seen = Vec::new();
    let text = "/a/notes.txt.cmdr-tmp-0f1e2d3c-4b5a-4968-8776-655443322110 and 0F1E2D3C-4B5A-4968-8776-655443322110 \
                then /notes.txt.cmdr-tmp-0f1e2d3c-4b5a-4968-8776-655443322110 café";
    assert_eq!(
        canonical(text, &mut seen),
        "/a/notes.txt.cmdr-tmp-<uuid 0> and <uuid 1> then /notes.txt.cmdr-tmp-<uuid 0> café"
    );
    assert_eq!(canonical("no-uuid-here-1234", &mut seen), "no-uuid-here-1234");
}

/// Neither side's id is the engine's local disk, which the delete start would
/// send to `std::fs` on the real disk.
#[test]
fn no_side_is_the_local_disk() {
    use crate::host::OperationVolumes;
    let engine = crate::testing::TestOperations::new();
    for id in [crate::fuzzing::world::SIDE_A_ID, crate::fuzzing::world::SIDE_B_ID] {
        assert!(engine.volumes().local_disk(id).is_none(), "{id}");
    }
}

/// What every run must show, whatever the program: every call on the
/// runtime, the shared fallback runtime never built, and every step that
/// started an operation settled once (`run.rs` asserts that part itself).
fn assert_ran_clean(name: &str, ran: &Ran) {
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

fn reached(ran: &Ran, witness: Witness) -> bool {
    match witness {
        Witness::Calls(side, method) => ran.calls.iter().any(|call| call.side == side && call.method == method),
        Witness::Never(side, method) => !ran.calls.iter().any(|call| call.side == side && call.method == method),
    }
}

/// Every seed twice, then the set again in reverse, as the per-land replay
/// runs them: each run passes, and state one seed leaves can't change the
/// next one's verdict.
#[test]
fn every_seed_runs_clean_twice_and_again_in_reverse() {
    let order = SEEDS.iter().chain(SEEDS.iter()).chain(SEEDS.iter().rev());
    for seed in order {
        let program = (seed.program)();
        let ran = run_program(&program);
        assert_ran_clean(seed.name, &ran);
        for (at, step) in ran.steps.iter().enumerate() {
            match &step.outcome {
                StepOutcome::Refused(refusal) => panic!("{}: step {at} refused: {refusal:?}\n{program:?}", seed.name),
                StepOutcome::NothingToDo => panic!("{}: step {at} did nothing: {step:?}\n{program:?}", seed.name),
                StepOutcome::Settled | StepOutcome::Touched => {}
            }
            assert_ne!(
                step.interrupt,
                InterruptFate::NeverFired,
                "{}: step {at}'s interrupt went dead",
                seed.name
            );
        }
    }
}

#[test]
fn every_seed_reaches_the_route_it_names() {
    for seed in SEEDS {
        let ran = run_program(&(seed.program)());
        assert!(
            seed.witness.iter().all(|witness| reached(&ran, *witness)),
            "{}: no {:?} in the trace of {:#?}:\n{}",
            seed.name,
            seed.witness,
            ran.steps,
            ran.calls
                .iter()
                .map(|call| format!("{:?} {} {:?}", call.side, call.method, call.paths))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

/// Every seed's bytes decode back to the program listed for it.
#[test]
fn every_seed_round_trips_through_its_bytes() {
    for seed in SEEDS {
        let program = (seed.program)();
        assert_eq!(Program::decode(&program.encode()), program, "{}", seed.name);
    }
}

/// Whether `program` moves into the archive from a side whose delete can be
/// turned down (it refuses every delete, or the step's interrupt fails a call
/// or drops the session): the move completes and the sources it couldn't
/// remove stay, reported nowhere, which the oracle rightly calls a missing
/// delivery (`docs/specs/generated-sequences-plan.md` § "Yield so far", the
/// unreported zip move). A cell over random programs leaves those out until
/// the finding is triaged, rather than judge around it.
pub(super) fn meets_an_unreported_zip_move(program: &Program) -> bool {
    use crate::fuzzing::personality::Pair;
    use crate::fuzzing::program::{InterruptKind, StepKind};
    use crate::fuzzing::scripted_volume::Side;
    program.steps.iter().any(|step| {
        let personality = match (program.world.pair, step.side) {
            (Pair::Two(a, _), Side::A) | (Pair::Same(a), _) => a,
            (Pair::Two(_, b), Side::B) => b,
        };
        let refuses = personality.deletes_fail()
            || matches!(
                step.interrupt.kind,
                InterruptKind::Fail(_) | InterruptKind::SessionBlip | InterruptKind::SessionGone
            );
        step.kind == StepKind::MoveIntoZip && refuses
    })
}

/// Whether `program` may extract three or more items out of the archive in
/// one step, which the concurrent driver runs side by side: a remote-backed
/// archive reads on the blocking pool, so the call order there varies run to
/// run (`DETAILS.md` § "Determinism"). Verdicts hold; digests can't.
#[cfg_attr(
    not(tokio_unstable),
    expect(dead_code, reason = "only the seeded determinism cell compares digests")
)]
fn extracts_concurrently(program: &Program) -> bool {
    use crate::fuzzing::program::StepKind;
    program.steps.iter().any(|step| {
        matches!(step.kind, StepKind::CopyOutOfZip | StepKind::MoveOutOfZip) && step.sources.count_ones() >= 3
    })
}

/// Every drawn interrupt is recorded as fired or not, and a program of random
/// bytes still settles every step it starts.
#[test]
fn random_programs_run_to_the_end_and_record_their_interrupts() {
    let mut rng = crate::fuzzing::world::SplitMix::new(0xfeed);
    for round in 0..24 {
        let data: Vec<u8> = (0..super::super::program::MAX_INPUT_LEN).map(|_| rng.byte()).collect();
        let program = Program::decode(&data);
        if meets_an_unreported_zip_move(&program) {
            continue;
        }
        let ran = run_program(&program);
        assert_ran_clean(&format!("round {round}"), &ran);
        assert_eq!(ran.steps.len(), program.steps.len(), "round {round}");
        for (step, record) in program.steps.iter().zip(&ran.steps) {
            let drawn = step.interrupt.kind != super::InterruptKind::None;
            match &record.interrupt {
                InterruptFate::NoneDrawn => assert!(!drawn, "round {round}: {record:?}"),
                InterruptFate::Fired(fired) => {
                    assert!(drawn, "round {round}: {record:?}");
                    assert!(fired.at >= usize::from(step.interrupt.k), "round {round}: {record:?}");
                }
                InterruptFate::NeverFired => assert!(drawn, "round {round}: {record:?}"),
            }
            assert!(!record.resolved.is_empty(), "round {round}");
        }
    }
}

/// Exact determinism: the same program makes the same calls, events, and
/// final state. Only where tokio's RNG is seeded (`--cfg tokio_unstable`), run
/// by hand: `fuzzing/DETAILS.md` § "Determinism".
#[cfg(tokio_unstable)]
#[test]
fn determinism_every_seed_and_random_program_digests_equal_on_every_run() {
    let mut rng = crate::fuzzing::world::SplitMix::new(0xd1);
    let mut programs: Vec<Program> = SEEDS.iter().map(|seed| (seed.program)()).collect();
    for _ in 0..24 {
        let data: Vec<u8> = (0..super::super::program::MAX_INPUT_LEN).map(|_| rng.byte()).collect();
        let program = Program::decode(&data);
        if !meets_an_unreported_zip_move(&program) && !extracts_concurrently(&program) {
            programs.push(program);
        }
    }
    for program in &programs {
        let first = run_program(program);
        for _ in 0..3 {
            let again = run_program(program);
            if again.digest != first.digest {
                let at = first
                    .transcript
                    .iter()
                    .zip(&again.transcript)
                    .position(|(a, b)| a != b)
                    .unwrap_or(first.transcript.len().min(again.transcript.len()));
                panic!(
                    "two runs differ at line {at}:\n  first: {:?}\n  again: {:?}\n{program:?}",
                    first.transcript.get(at),
                    again.transcript.get(at)
                );
            }
        }
    }
}

/// A runtime like the harness's: one thread, the clock paused.
fn paused_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .expect("a runtime")
}

/// Regression anchor for a determinism threat: a zip edit applies on the
/// blocking pool, and tokio's paused clock must not jump past a timer while
/// a blocking task it awaits is still running (verified on tokio 1.54.1).
#[test]
fn the_paused_clock_waits_for_a_blocking_task_before_it_jumps() {
    let first = paused_runtime().block_on(async {
        // allowed-test-sleep: the blocking task's run time IS the subject.
        let blocking = tokio::task::spawn_blocking(|| std::thread::sleep(std::time::Duration::from_millis(50)));
        tokio::select! {
            biased;
            _ = blocking => "the blocking task",
            // allowed-test-sleep: a virtual-time timer racing the work, the subject.
            () = tokio::time::sleep(std::time::Duration::from_secs(10)) => "the timer",
        }
    });
    assert_eq!(first, "the blocking task");
}

/// The threat's other half, which is why the harness records every call's
/// thread: work on a plain `std::thread` holds nothing back, so the clock
/// jumps and a timer racing it fires first.
#[test]
fn the_paused_clock_does_not_wait_for_a_plain_thread() {
    let first = paused_runtime().block_on(async {
        let (done, finished) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            // allowed-test-sleep: the thread's run time IS the subject.
            std::thread::sleep(std::time::Duration::from_millis(50));
            let _ = done.send(());
        });
        tokio::select! {
            biased;
            _ = finished => "the thread",
            // allowed-test-sleep: a virtual-time timer racing the work, the subject.
            () = tokio::time::sleep(std::time::Duration::from_secs(10)) => "the timer",
        }
    });
    assert_eq!(first, "the timer");
}

/// The preview axis reaches the engine: a seeded hit spares the start its own
/// scan of the sources, a miss scans, and the incoherent hit still runs clean.
#[test]
fn a_seeded_preview_spares_the_start_its_scan() {
    use crate::fuzzing::program::{InterruptKind, Preview};
    let smb =
        crate::fuzzing::personality::Personality::normalize(crate::fuzzing::personality::Backend::Smb as u16).encode();
    let scans = |preview: Preview| {
        let mut program = crate::fuzzing::seeds::interrupted_copy(smb, InterruptKind::None, 0);
        program.steps[0].preview = preview;
        let ran = run_program(&program);
        assert_ran_clean(&format!("{preview:?}"), &ran);
        assert!(
            matches!(ran.steps[0].outcome, StepOutcome::Settled),
            "{:?}",
            ran.steps[0]
        );
        ran.calls
            .iter()
            .filter(|call| call.method == "scan_for_copy_batch_with_boundary")
            .count()
    };
    assert_eq!(scans(Preview::Miss), 1);
    assert_eq!(scans(Preview::HitWithPerPath), 0);
    scans(Preview::HitWithoutPerPath);
}
