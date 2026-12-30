//! What a move's closing stages show while they stand still on a Pause.

use std::time::Duration;

use super::*;
use crate::comparing_progress::ComparingProgress;
use crate::event_sinks::CollectorEventSink;
use crate::testing::TestOperations;

/// Far more than the test takes, so nothing but the first tick is due.
const NEVER: Duration = Duration::from_secs(3_600);

fn shown(events: &CollectorEventSink) -> Vec<(usize, u64, Option<String>)> {
    let progress = events.progress.lock_ignore_poison();
    let said = |event: &WriteProgressEvent| (event.files_done, event.bytes_done, event.current_file.clone());
    progress.iter().map(said).collect()
}

fn name(text: &str) -> Option<String> {
    Some(text.to_string())
}

#[test]
fn a_pause_catches_up_with_the_originals_that_went() {
    let engine = TestOperations::new();
    let state = Arc::new(engine.new_operation_state(NEVER));
    let (events, id) = (CollectorEventSink::new(), OperationId::from_wire("op-originals"));
    let progress = OriginalsProgress::open(&events, &state, (&id, WriteOperationType::Move), 0, 9);

    progress.tick(1, || name("a"));
    progress.tick(2, || name("b"));
    progress.catch_up_if_paused();
    assert_eq!(shown(&events), [(0, 0, None)], "throttled while it goes on");

    state.pause_gate.pause();
    progress.catch_up_if_paused();
    progress.catch_up_if_paused();
    // One that was under way when the Pause came.
    progress.tick(3, || name("c"));
    assert_eq!(shown(&events)[1..], [(2, 0, name("b")), (3, 0, name("c"))]);
}

#[test]
fn a_pause_catches_up_with_the_files_that_were_compared() {
    let engine = TestOperations::new();
    let state = Arc::new(engine.new_operation_state(NEVER));
    let (events, id) = (CollectorEventSink::new(), OperationId::from_wire("op-comparing"));
    let progress = ComparingProgress::new(&events, &state, &id, (3, 30));

    progress.begin(name("a"), 10);
    progress.compared(10);
    progress.end(10);
    progress.begin(name("b"), 10);
    progress.compared(4);
    progress.catch_up_if_paused();
    assert_eq!(shown(&events), [(0, 0, name("a"))], "throttled while it goes on");

    state.pause_gate.pause();
    progress.catch_up_if_paused();
    progress.catch_up_if_paused();
    assert_eq!(shown(&events)[1..], [(1, 14, name("b"))]);
}
