//! The clauses over an archive's entries: clause 6 trips on a torn archive
//! and on an edit that landed the wrong entries, and its lawful twins pass;
//! clause 4 keeps a move's sources where the archive routes say they stay.

use super::*;

/// Side A holds `/box.zip` (its raw bytes `raw`) with `/box.zip!/a.txt`
/// and `/box.zip!/b.txt`, beside the `/src` and `/dest` the other cells use.
fn zipped(raw: &[u8]) -> Vec<(&'static str, &'static str, Node)> {
    let mut entries = start();
    entries.extend([
        (A, "/box.zip", file(raw)),
        (A, "/box.zip!", Node::Dir),
        (A, "/box.zip!/a.txt", file(b"z001|a")),
        (A, "/box.zip!/b.txt", file(b"z002|b")),
    ]);
    entries
}

fn delete_a() -> StepAct {
    StepAct::ZipEdit {
        volume: A.to_owned(),
        archive: "/box.zip".to_owned(),
        change: ZipChange::Delete(vec!["/box.zip!/a.txt".to_owned()]),
    }
}

fn failed() -> WriteErrorEvent {
    WriteErrorEvent {
        operation_id: "op".to_owned(),
        operation_type: WriteOperationType::ArchiveEdit,
        error: WriteOperationError::Cancelled { message: "test".into() },
        progress_at_stop: None,
    }
}

#[test]
fn clause_6_an_edit_that_landed_whole_passes_and_one_that_tore_the_archive_trips_it() {
    let before = snapshot(&zipped(b"PK|old"));
    let edited = snapshot(&without(zipped(b"PK|new"), &["/box.zip!/a.txt"]));
    let done = complete(WriteOperationType::ArchiveEdit);
    judge(&before, &edited, &delete_a(), Outcome::Complete(&done));
    // The name holds bytes no reader reads: a part, not an archive.
    let torn = snapshot(&without(
        zipped(b"PK|part"),
        &["/box.zip!", "/box.zip!/a.txt", "/box.zip!/b.txt"],
    ));
    trips(ARCHIVE_TORN, || {
        judge(&before, &torn, &delete_a(), Outcome::Failed(&failed()));
    });
    // The name is empty after an edit.
    let gone = snapshot(&without(
        zipped(b""),
        &["/box.zip", "/box.zip!", "/box.zip!/a.txt", "/box.zip!/b.txt"],
    ));
    trips(ARCHIVE_TORN, || {
        judge(&before, &gone, &delete_a(), Outcome::Failed(&failed()));
    });
}

#[test]
fn clause_6_a_completed_edit_holds_exactly_its_change_and_a_failed_one_one_side_of_it() {
    let before = snapshot(&zipped(b"PK|old"));
    // The wrong entry went.
    let wrong = snapshot(&without(zipped(b"PK|new"), &["/box.zip!/b.txt"]));
    let done = complete(WriteOperationType::ArchiveEdit);
    trips(ARCHIVE_TORN, || {
        judge(&before, &wrong, &delete_a(), Outcome::Complete(&done));
    });
    // A failed edit may leave the old entries; never a third set.
    judge(&before, &before.clone(), &delete_a(), Outcome::Failed(&failed()));
    trips(ARCHIVE_TORN, || {
        judge(&before, &wrong, &delete_a(), Outcome::Failed(&failed()));
    });
}

#[test]
fn clause_6_a_share_that_stayed_away_mid_swap_may_hold_the_original_at_its_aside() {
    let before = snapshot(&zipped(b"PK|old"));
    let aside = "/box.zip.cmdr-tmp-00000000-0000-0000-0000-000000000003";
    let mut entries = without(
        zipped(b""),
        &["/box.zip", "/box.zip!", "/box.zip!/a.txt", "/box.zip!/b.txt"],
    );
    entries.push((A, aside, file(b"PK|old")));
    let after = snapshot(&entries);
    trips(ARCHIVE_TORN, || {
        judge(&before, &after, &delete_a(), Outcome::Failed(&failed()));
    });
    let gone = Leniency {
        sessions_gone: vec![A.to_owned()],
        ..Leniency::default()
    };
    let torn = catch_unwind(AssertUnwindSafe(|| {
        assert_step_was_safe(&before, &after, &delete_a(), Outcome::Failed(&failed()), &gone);
    }));
    // Clause 6 holds; what the aside keeps unreported is clause 1's to judge.
    let text = torn
        .err()
        .and_then(|panic| panic.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    assert!(!text.starts_with(ARCHIVE_TORN), "{text}");
}

/// A move of A's `/box.zip!/a.txt` (out) onto B's `/dest`, or of A's
/// `/src/one.txt` into `/box.zip!`.
fn archive_move(out: bool) -> StepAct {
    StepAct::Transfer(Transfer {
        is_move: true,
        source_volume: A.to_owned(),
        sources: vec![if out { "/box.zip!/a.txt" } else { "/src/one.txt" }.to_owned()],
        dest_volume: if out { B } else { A }.to_owned(),
        dest_folder: if out { "/dest" } else { "/box.zip!" }.to_owned(),
        policy: ConflictResolution::Stop,
        answer: ConflictResolution::Skip,
        rewrites: Some("/box.zip".to_owned()),
    })
}

#[test]
fn clause_4_a_move_out_whose_landing_isnt_durable_keeps_its_sources_and_says_so() {
    let before = snapshot(&zipped(b"PK|old"));
    let mut entries = zipped(b"PK|old");
    entries.push((B, "/dest/a.txt", file(b"z001|a")));
    let after = snapshot(&entries);
    let mut event = complete(WriteOperationType::Move);
    trips(DELIVERY_MISSING, || {
        judge(&before, &after, &archive_move(true), Outcome::Complete(&event));
    });
    event.durability_unconfirmed = Some(crate::types::DurabilityUnconfirmed { volume_name: None });
    judge(&before, &after, &archive_move(true), Outcome::Complete(&event));
}

#[test]
fn clause_4_a_move_into_an_archive_that_skipped_anything_keeps_every_source() {
    // `/src/b.txt` clashes with the archive's `b.txt` and is skipped, so the
    // move removes no source at all, `/src/one.txt` included.
    let mut start = zipped(b"PK|old");
    start.push((A, "/src/b.txt", file(b"a002|b")));
    let before = snapshot(&start);
    let mut entries = zipped(b"PK|new");
    entries.push((A, "/src/b.txt", file(b"a002|b")));
    entries.push((A, "/box.zip!/one.txt", file(b"a001|one")));
    let after = snapshot(&entries);
    let act = match archive_move(false) {
        StepAct::Transfer(transfer) => StepAct::Transfer(Transfer {
            sources: vec!["/src/b.txt".to_owned(), "/src/one.txt".to_owned()],
            policy: ConflictResolution::Skip,
            ..transfer
        }),
        _ => unreachable!(),
    };
    let mut event = complete(WriteOperationType::ArchiveEdit);
    trips(DELIVERY_MISSING, || {
        judge(&before, &after, &act, Outcome::Complete(&event));
    });
    event.files_skipped = 1;
    judge(&before, &after, &act, Outcome::Complete(&event));
}
