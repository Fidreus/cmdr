//! What a full aggregation reports while it runs: the numbers behind the "saving
//! your index" progress a person watches after a first scan.

use super::*;

/// The `(current, total)` pairs a run reported in one phase.
fn reported(progress: &[AggregationProgress], phase: AggregationPhase) -> Vec<(u64, u64)> {
    progress
        .iter()
        .filter(|step| step.phase == phase)
        .map(|step| (step.current, step.total))
        .collect()
}

/// Both long phases start at zero and move on every thousand directories, never
/// past the total: a bar that jumps to the end, or sits at zero, says nothing.
#[test]
fn both_long_phases_report_every_thousand_directories() {
    let (conn, _dir) = open_temp_conn();
    // With the root that's 2,500 directories.
    let dirs: Vec<EntryRow> = (2..=2_500)
        .map(|id| make_dir(id, ROOT_ID, &format!("dir-{id}")))
        .collect();
    insert_entries(&conn, &dirs);

    let mut progress = Vec::new();
    let count = compute_all_aggregates_reported(&conn, &mut |step| progress.push(step)).unwrap();

    assert_eq!(count, 2_500);
    assert_eq!(
        reported(&progress, AggregationPhase::Computing),
        [(0, 2_500), (1_000, 2_500), (2_000, 2_500)]
    );
    assert_eq!(
        reported(&progress, AggregationPhase::Writing),
        [(0, 2_500), (1_000, 2_500), (2_000, 2_500), (2_500, 2_500)]
    );
}
