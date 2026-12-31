//! Part of `conflict_preflight.rs`, split out as a `#[path]` child so the
//! module itself stays readable. `super::` here is `conflict_preflight`.
#![cfg(unix)] // POSIX-only cells: `LocalPosixVolume`, POSIX modes, or errnos (windows-port plan, tasks 35 and 36).

use super::{Deadline, SourceItemInput, VolumeScanError, merge_source_sides_from_stats};
use crate::host::testing::PaneListings;
use crate::testing::TestOperations;
use cmdr_fs::app_path;
use cmdr_fs::app_path::{AppName, AppPath, PathArithmetic};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::testing::{WedgedVolume, test_volume_id};
use cmdr_fs::volume::{InMemoryVolume, ScanConflict, Volume, WatchCoverage};
use cmdr_listing::testing::{TestListing, WatchCoverageVolume};
use cmdr_local::LocalPosixVolume;
use std::sync::Arc;
use std::time::Duration;

/// The check must answer, or say it couldn't, within its budget — including
/// when the volumes it asks have stopped answering entirely.
///
/// A user watching `Checking for conflicts…` over a share whose connection
/// had dropped waited it out for minutes. Each leg owning its own timeout is
/// not enough: the legs run in sequence, so the promise is their SUM, and a
/// leg with no timeout at all (the volume resolves) makes it unbounded.
#[tokio::test]
async fn a_check_against_volumes_that_never_answer_gives_up_inside_its_budget() {
    let engine = TestOperations::new();
    let budget = Duration::from_millis(300);
    engine.volumes().register(
        &test_volume_id("wedged-source"),
        Arc::new(WedgedVolume::new("WedgedSource")) as Arc<dyn Volume>,
    );
    engine.volumes().register(
        &test_volume_id("wedged-dest"),
        Arc::new(WedgedVolume::new("WedgedDest")) as Arc<dyn Volume>,
    );

    let started = std::time::Instant::now();
    let outcome = tokio::time::timeout(
        Duration::from_secs(5),
        engine.scan_volume_for_conflicts_within(
            Deadline::new(budget),
            String::from("test-check"),
            test_volume_id(&String::from("wedged-dest")),
            vec![SourceItemInput {
                name: String::from("holiday.mov"),
                size: 0,
                modified: None,
                is_directory: false,
            }],
            String::from("/incoming"),
            Some(test_volume_id(&String::from("wedged-source"))),
            Some(crate::testing::app_paths_of([String::from("/media/holiday.mov")])),
        ),
    )
    .await
    .expect("the check must come back on its own, not be cut off by the test");

    let err = outcome.expect_err("a check that never reached either volume cannot report 'no conflicts'");
    assert!(
        matches!(err, VolumeScanError::TimedOut),
        "and it says WHY by variant, so the dialog can offer a retry without reading a sentence"
    );
    assert!(
        started.elapsed() < budget * 4,
        "the whole check owes one budget, not one per leg: took {:?}",
        started.elapsed()
    );
}

/// A source that won't answer costs its OWN leg, never the destination's.
///
/// The source stat is an optional refinement — the code says so, and falls
/// back to the caller's name-only items when it fails. But it used to share
/// one budget with the destination scan, so a source that never answered
/// spent all 30 s and the destination scan then failed instantly, reporting
/// `couldn't read the destination (timed out)` for a destination it had
/// never asked. That is what a user saw on 2026-08-27 (`ERR-AYVM4`): the
/// source was one 119k-file folder, and the recursive walk the scan used to
/// run could never have finished inside any budget.
#[tokio::test]
async fn a_source_that_never_answers_still_lets_the_destination_answer() {
    let engine = TestOperations::new();
    let dest_dir = tempfile::tempdir().expect("dest dir");
    std::fs::write(dest_dir.path().join("photo.jpg"), b"theirs").expect("write dest");
    engine.volumes().register(
        &test_volume_id("starving-source"),
        Arc::new(WedgedVolume::new("WedgedSource")) as Arc<dyn Volume>,
    );
    engine.volumes().register(
        &test_volume_id("starving-dest"),
        Arc::new(LocalPosixVolume::local_folder(
            "Dest",
            dest_dir.path(),
            crate::host::testing::pane_order_host(),
        )) as Arc<dyn Volume>,
    );

    let budget = Duration::from_millis(900);
    let conflicts = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(budget),
            String::from("test-check"),
            test_volume_id(&String::from("starving-dest")),
            vec![input("photo.jpg")],
            dest_dir.path().to_string_lossy().into_owned(),
            Some(test_volume_id(&String::from("starving-source"))),
            Some(crate::testing::app_paths_of([String::from("/media/photo.jpg")])),
        )
        .await
        .expect("the destination is fine, so the check answers rather than blaming it");

    assert_eq!(
        conflicts.len(),
        1,
        "the clash is real and the dialog still has to say so, name-only hints or not"
    );
}

/// The source side is read for the COLLISIONS only, after the destination answered: a
/// paste into a folder holding none of its names reads no source at all. Before, every
/// top-level source was stated first, so 200,000 of them cost seconds before the
/// destination was even asked; here a source that never answers would spend its whole
/// share if it were asked.
#[tokio::test]
async fn a_check_with_no_collisions_never_asks_the_source() {
    let engine = TestOperations::new();
    let dest_dir = tempfile::tempdir().expect("dest dir");
    engine.volumes().register(
        &test_volume_id("unasked-source"),
        Arc::new(WedgedVolume::new("WedgedSource")) as Arc<dyn Volume>,
    );
    engine.volumes().register(
        &test_volume_id("empty-dest"),
        Arc::new(LocalPosixVolume::local_folder(
            "Dest",
            dest_dir.path(),
            crate::host::testing::pane_order_host(),
        )) as Arc<dyn Volume>,
    );

    let budget = Duration::from_secs(3);
    let started = std::time::Instant::now();
    let conflicts = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(budget),
            String::from("test-check"),
            test_volume_id(&String::from("empty-dest")),
            vec![input("photo.jpg")],
            dest_dir.path().to_string_lossy().into_owned(),
            Some(test_volume_id(&String::from("unasked-source"))),
            Some(crate::testing::app_paths_of([String::from("/media/photo.jpg")])),
        )
        .await
        .expect("an empty destination answers");

    assert!(conflicts.is_empty());
    assert!(
        started.elapsed() < budget / 3,
        "the source's stat share was never spent: took {:?}",
        started.elapsed()
    );
}

/// A source pasted into the folder it already lives in is a request to
/// DUPLICATE it, and both engines answer it by silently auto-renaming
/// (`crates/cmdr-operations/src/transfer/DETAILS.md` § "Self-collision (duplicating in
/// place)"). The pre-flight matches destination entries by NAME, so without
/// the filter every source of a same-folder copy comes back as its own
/// conflict, and the dialog announces a conflict count, shows the
/// overwrite/skip/rename radios, and hands the backend a pre-known-conflict
/// list naming every source.
#[tokio::test]
async fn a_same_folder_copy_finds_no_conflicts() {
    let engine = TestOperations::new();
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("photo.jpg"), b"bytes").expect("write source");
    std::fs::create_dir(dir.path().join("docs")).expect("create source dir");
    engine.volumes().register(
        &test_volume_id("self-collision-scan"),
        Arc::new(LocalPosixVolume::local_folder(
            "Duplicates",
            dir.path(),
            crate::host::testing::pane_order_host(),
        )) as Arc<dyn Volume>,
    );

    let conflicts = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(Duration::from_secs(5)),
            String::from("test-check"),
            test_volume_id(&String::from("self-collision-scan")),
            vec![input("photo.jpg"), input("docs")],
            dir.path().to_string_lossy().into_owned(),
            Some(test_volume_id(&String::from("self-collision-scan"))),
            Some(crate::testing::app_paths_of([
                dir.path().join("photo.jpg").to_string_lossy().into_owned(),
                dir.path().join("docs").to_string_lossy().into_owned(),
            ])),
        )
        .await
        .expect("the scan answers");

    assert!(
        conflicts.is_empty(),
        "an item landing on itself is a duplicate, not a conflict, but the scan reported {conflicts:?}"
    );
}

/// The other half of the same rule: a DIFFERENT file of the same name is
/// still in the way, and the dialog still has to say so.
#[tokio::test]
async fn a_different_file_of_the_same_name_is_still_a_conflict() {
    let engine = TestOperations::new();
    let source_dir = tempfile::tempdir().expect("source dir");
    let dest_dir = tempfile::tempdir().expect("dest dir");
    std::fs::write(source_dir.path().join("photo.jpg"), b"mine").expect("write source");
    std::fs::write(dest_dir.path().join("photo.jpg"), b"theirs").expect("write dest");
    engine.volumes().register(
        &test_volume_id("self-collision-scan-source"),
        Arc::new(LocalPosixVolume::local_folder(
            "Source",
            source_dir.path(),
            crate::host::testing::pane_order_host(),
        )) as Arc<dyn Volume>,
    );
    engine.volumes().register(
        &test_volume_id("self-collision-scan-dest"),
        Arc::new(LocalPosixVolume::local_folder(
            "Dest",
            dest_dir.path(),
            crate::host::testing::pane_order_host(),
        )) as Arc<dyn Volume>,
    );

    let conflicts = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(Duration::from_secs(5)),
            String::from("test-check"),
            test_volume_id(&String::from("self-collision-scan-dest")),
            vec![input("photo.jpg")],
            dest_dir.path().to_string_lossy().into_owned(),
            Some(test_volume_id(&String::from("self-collision-scan-source"))),
            Some(crate::testing::app_paths_of([source_dir
                .path()
                .join("photo.jpg")
                .to_string_lossy()
                .into_owned()])),
        )
        .await
        .expect("the scan answers");

    assert_eq!(conflicts.len(), 1, "a real clash still reaches the dialog");
    assert_eq!(conflicts[0].source_path, "photo.jpg");
}

/// One batch holding both kinds: the items landing on themselves drop, and the one
/// a different file blocks stays, whichever source the batch lists it beside. The
/// filter hashes identities instead of pairing every source with every clash, so this
/// pins that the batch answer is the per-pair one.
#[tokio::test]
async fn a_batch_drops_only_the_clashes_that_are_its_own_sources() {
    let engine = TestOperations::new();
    let dir = tempfile::tempdir().expect("temp dir");
    let here = dir.path().join("here");
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir(&here).expect("create here");
    std::fs::create_dir(&elsewhere).expect("create elsewhere");
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(here.join(name), b"here").expect("write a dest file");
    }
    std::fs::write(elsewhere.join("b.txt"), b"elsewhere").expect("write the other b");
    engine.volumes().register(
        &test_volume_id("mixed-batch"),
        Arc::new(LocalPosixVolume::local_folder(
            "Mixed",
            dir.path(),
            crate::host::testing::pane_order_host(),
        )) as Arc<dyn Volume>,
    );

    let conflicts = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(Duration::from_secs(5)),
            String::from("test-check"),
            test_volume_id(&String::from("mixed-batch")),
            vec![input("a.txt"), input("b.txt"), input("c.txt")],
            here.to_string_lossy().into_owned(),
            Some(test_volume_id(&String::from("mixed-batch"))),
            Some(crate::testing::app_paths_of([
                here.join("a.txt"),
                elsewhere.join("b.txt"),
                here.join("c.txt"),
            ])),
        )
        .await
        .expect("the scan answers");

    let found: Vec<&str> = conflicts.iter().map(|c| c.source_path.as_str()).collect();
    assert_eq!(found, ["b.txt"], "only the clash with a different file stays");
}

/// A source reached through a symlinked parent is the same file, and the
/// LOCAL engine (which a both-local transfer routes to) settles it with
/// `dev+ino`. A folded-path comparison would miss it and the dialog would
/// invent a conflict the engine then silently duplicates past.
#[tokio::test]
async fn a_source_reached_through_a_symlinked_parent_finds_no_conflicts() {
    let engine = TestOperations::new();
    let dir = tempfile::tempdir().expect("temp dir");
    let real = dir.path().join("real");
    std::fs::create_dir(&real).expect("create real dir");
    std::fs::write(real.join("photo.jpg"), b"bytes").expect("write source");
    let link = dir.path().join("link");
    cmdr_fs::testing::symlink(&real, &link).expect("symlink the parent");
    engine.volumes().register(
        &test_volume_id("self-collision-scan-symlink"),
        Arc::new(LocalPosixVolume::local_folder(
            "Duplicates",
            dir.path(),
            crate::host::testing::pane_order_host(),
        )) as Arc<dyn Volume>,
    );

    let conflicts = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(Duration::from_secs(5)),
            String::from("test-check"),
            test_volume_id(&String::from("self-collision-scan-symlink")),
            vec![input("photo.jpg")],
            real.to_string_lossy().into_owned(),
            Some(test_volume_id(&String::from("self-collision-scan-symlink"))),
            Some(crate::testing::app_paths_of([link
                .join("photo.jpg")
                .to_string_lossy()
                .into_owned()])),
        )
        .await
        .expect("the scan answers");

    assert!(
        conflicts.is_empty(),
        "the symlinked route names the same file, so it is a duplicate: got {conflicts:?}"
    );
}

/// The cross-volume arm of the same rule. No backend out here offers an
/// inode, so identity is one volume, the same parent, and a folded LEAF, and
/// that fold is what makes a case-differing name (an SMB share, a macOS
/// volume) count. A case-differing PARENT deliberately does not: see
/// `transfer/volume/item_identity.rs::is_the_same_volume_path`.
#[tokio::test]
async fn a_same_folder_copy_on_a_remote_volume_finds_no_conflicts() {
    let engine = TestOperations::new();
    let volume = Arc::new(InMemoryVolume::new("Device")) as Arc<dyn Volume>;
    volume.create_directory(app_path!("/photos")).await.expect("create dir");
    volume
        .create_file(app_path!("/photos/photo.jpg"), b"pixels")
        .await
        .expect("create file");
    engine
        .volumes()
        .register(&test_volume_id("self-collision-scan-device"), Arc::clone(&volume));

    let conflicts = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(Duration::from_secs(5)),
            String::from("test-check"),
            test_volume_id(&String::from("self-collision-scan-device")),
            vec![input("photo.jpg")],
            String::from("/photos"),
            Some(test_volume_id(&String::from("self-collision-scan-device"))),
            Some(crate::testing::app_paths_of([String::from("/photos/Photo.JPG")])),
        )
        .await
        .expect("the scan answers");

    assert!(
        conflicts.is_empty(),
        "the folded leaf names the same item, so it is a duplicate: got {conflicts:?}"
    );
}

/// The dialog and the engine have to agree, so the pre-flight draws the
/// parent line in the same place: a source from a differently-cased folder is
/// a real clash, not a duplicate. Dropping it here would announce "no
/// conflicts" for a transfer the engine then prompts about.
#[tokio::test]
async fn a_source_from_a_case_differing_folder_is_still_a_conflict() {
    let engine = TestOperations::new();
    let volume = Arc::new(InMemoryVolume::new("Device")) as Arc<dyn Volume>;
    for dir in ["/photos", "/PHOTOS"] {
        volume
            .create_directory(AppPath::from_normalized(dir).expect("a canonical path"))
            .await
            .expect("create dir");
        volume
            .create_file(
                &AppPath::from_normalized(dir)
                    .expect("a canonical path")
                    .join(AppName::from_app_spelling("photo.jpg").expect("one name"))
                    .expect("joins"),
                b"pixels",
            )
            .await
            .expect("create file");
    }
    engine
        .volumes()
        .register(&test_volume_id("self-collision-scan-case-parent"), Arc::clone(&volume));

    let conflicts = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(Duration::from_secs(5)),
            String::from("test-check"),
            test_volume_id(&String::from("self-collision-scan-case-parent")),
            vec![input("photo.jpg")],
            String::from("/photos"),
            Some(test_volume_id(&String::from("self-collision-scan-case-parent"))),
            Some(crate::testing::app_paths_of([String::from("/PHOTOS/photo.jpg")])),
        )
        .await
        .expect("the scan answers");

    assert_eq!(
        conflicts.len(),
        1,
        "a differently-cased parent is another folder as far as we may say: got {conflicts:?}"
    );
}

/// Two volumes that happen to spell a path the same way hold two different
/// items, so the clash is real and the dialog still has to say so.
#[tokio::test]
async fn the_same_path_on_two_volumes_is_still_a_conflict() {
    let engine = TestOperations::new();
    let source = Arc::new(InMemoryVolume::new("Source")) as Arc<dyn Volume>;
    let dest = Arc::new(InMemoryVolume::new("Dest")) as Arc<dyn Volume>;
    for volume in [&source, &dest] {
        volume.create_directory(app_path!("/photos")).await.expect("create dir");
        volume
            .create_file(app_path!("/photos/photo.jpg"), b"pixels")
            .await
            .expect("create file");
    }
    engine
        .volumes()
        .register(&test_volume_id("self-collision-scan-two-source"), source);
    engine
        .volumes()
        .register(&test_volume_id("self-collision-scan-two-dest"), dest);

    let conflicts = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(Duration::from_secs(5)),
            String::from("test-check"),
            test_volume_id(&String::from("self-collision-scan-two-dest")),
            vec![input("photo.jpg")],
            String::from("/photos"),
            Some(test_volume_id(&String::from("self-collision-scan-two-source"))),
            Some(crate::testing::app_paths_of([String::from("/photos/photo.jpg")])),
        )
        .await
        .expect("the scan answers");

    assert_eq!(conflicts.len(), 1, "two volumes, two items, one real clash");
}

/// Sources the user picked in a pane a live watch keeps fresh are stat'ed from
/// that pane, with no request to the source volume.
///
/// Each stat on MTP lists the whole parent folder, and the check fans out 16 at a
/// time, so a 101-photo paste out of `/DCIM/Camera` queued sixteen 818-entry
/// listings back to back while the copy waited (ERR-44S2Q). The pane the
/// selection came from already holds every answer the merge needs.
#[tokio::test]
async fn source_stats_come_from_the_watched_pane_they_were_picked_in() {
    // The engine asks the panes; the panes' listing engine asks the source's
    // watch coverage, so the panes are shown the source too.
    let panes = PaneListings::new();
    let engine = TestOperations::seeing(&panes);
    let source = Arc::new(WatchCoverageVolume::new("PaneSource", WatchCoverage::EveryWriter));
    engine.volumes().register(
        &test_volume_id("pane-stat-source"),
        Arc::clone(&source) as Arc<dyn Volume>,
    );
    panes.show_volume(
        &test_volume_id("pane-stat-source"),
        Arc::clone(&source) as Arc<dyn Volume>,
    );
    let dest = Arc::new(InMemoryVolume::new("Dest")) as Arc<dyn Volume>;
    dest.create_directory(app_path!("/Burst"))
        .await
        .expect("seeding the destination folder");
    engine
        .volumes()
        .register(&test_volume_id("pane-stat-dest"), Arc::clone(&dest));

    let dir = "/phone/Camera";
    let _pane = TestListing::new()
        .volume("pane-stat-source")
        .path(dir)
        .entries(vec![
            FileEntry::test_row("a.jpg", format!("{dir}/a.jpg"), false, false),
            FileEntry::test_row("Burst", format!("{dir}/Burst"), true, false),
        ])
        .insert(panes.panes(), "pane-stat-source");

    // The caller's placeholder says `Burst` is a file; only a stat can correct it.
    let conflicts = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(Duration::from_secs(5)),
            String::from("test-check"),
            test_volume_id(&String::from("pane-stat-dest")),
            vec![input("a.jpg"), input("Burst")],
            String::from("/"),
            Some(test_volume_id(&String::from("pane-stat-source"))),
            Some(crate::testing::app_paths_of([
                format!("{dir}/a.jpg"),
                format!("{dir}/Burst"),
            ])),
        )
        .await
        .expect("the scan answers");

    let burst = conflicts
        .iter()
        .find(|conflict| conflict.dest_path.ends_with("Burst"))
        .expect("the destination folder clashes");
    assert!(
        burst.source_is_directory,
        "the pane's answer must reach the merge: `Burst` is a folder, got {conflicts:?}"
    );
    assert_eq!(
        source.metadata_calls(),
        0,
        "every source sits in a watched pane listing, so none may cost a round trip"
    );
}

/// The page sends the paths alone, so the names it used to send come from here.
#[test]
fn the_items_of_a_check_are_named_by_their_paths_or_by_the_name_the_dialog_gave() {
    let names = |paths: &[&str], given: Option<&str>| -> Vec<String> {
        let paths: Vec<String> = paths.iter().map(ToString::to_string).collect();
        let items = SourceItemInput::of_sources(&paths, given, false);
        items.into_iter().map(|item| item.name).collect()
    };
    assert_eq!(
        names(
            &["/a/b.txt", "/a/dir/", "bare.jpg", "sftp://h:22/x", "/a/../c", "/"],
            None
        ),
        ["b.txt", "dir", "bare.jpg", "x", "c", "/"]
    );
    assert_eq!(names(&["/a/b.txt"], Some("backup.txt")), ["backup.txt"]);
}

fn input(name: &str) -> SourceItemInput {
    SourceItemInput {
        name: name.to_string(),
        size: 0,
        modified: None,
        is_directory: false,
    }
}

fn stat(path: &str, is_dir: bool, bytes: u64) -> (app_path::AppPathBuf, FileEntry) {
    let app = AppPath::from_normalized(path).expect("canonical");
    let name = app.file_name().map(|name| name.wire().into_owned()).unwrap_or_default();
    (
        app.to_owned(),
        FileEntry {
            size: Some(bytes),
            ..FileEntry::test_row(name, path, is_dir, false)
        },
    )
}

fn clash(name: &str) -> ScanConflict {
    ScanConflict {
        source_path: name.to_string(),
        dest_path: format!("/dest/{name}"),
        source_size: 0,
        dest_size: 1,
        source_modified: None,
        dest_modified: None,
        source_is_directory: false,
        dest_is_directory: false,
    }
}

#[test]
fn overlays_the_real_directory_flag_onto_each_collisions_source_side() {
    let mut conflicts = vec![clash("photos"), clash("readme.txt")];
    let stats = vec![stat("/src/photos", true, 999_999), stat("/src/readme.txt", false, 42)];

    merge_source_sides_from_stats(&mut conflicts, &stats, None);

    // The directory is now flagged as such; whatever size the stat reported for
    // it is deliberately NOT copied (a dir's conflict size is meaningless).
    assert!(conflicts[0].source_is_directory);
    assert_eq!(conflicts[0].source_size, 0);
    // The file gets its real size.
    assert!(!conflicts[1].source_is_directory);
    assert_eq!(conflicts[1].source_size, 42);
}

#[test]
fn keeps_caller_values_when_no_stat_hit() {
    let mut conflicts = vec![ScanConflict {
        source_size: 7,
        source_modified: Some(123),
        source_is_directory: true,
        ..clash("ghost")
    }];
    let stats = vec![stat("/src/other", false, 1)];

    merge_source_sides_from_stats(&mut conflicts, &stats, None);

    // No matching name → the caller's values survive untouched.
    assert!(conflicts[0].source_is_directory);
    assert_eq!(conflicts[0].source_size, 7);
    assert_eq!(conflicts[0].source_modified, Some(123));
}

#[test]
fn a_named_target_keeps_its_original_sources_type_and_size() {
    let mut conflicts = vec![clash("new-name.txt")];
    let stats = vec![stat("/src/original.txt", false, 42)];
    merge_source_sides_from_stats(&mut conflicts, &stats, Some(app_path!("/src/original.txt")));
    assert_eq!(conflicts[0].source_path, "new-name.txt");
    assert_eq!(conflicts[0].source_size, 42);
    assert!(!conflicts[0].source_is_directory);

    let stats = vec![stat("/src/original-folder", true, 999)];
    merge_source_sides_from_stats(&mut conflicts, &stats, Some(app_path!("/src/original-folder")));
    assert!(conflicts[0].source_is_directory);
}

/// A dialog that closes (or retargets) stops its check: the check answers
/// `Cancelled` at once instead of waiting out its legs. A closed dialog's
/// 200,000-path check used to run on for 10.9 s beside the next one (#1950).
#[tokio::test]
async fn a_cancelled_check_answers_cancelled_without_waiting_out_its_legs() {
    let engine = TestOperations::new();
    engine.volumes().register(
        &test_volume_id("wedged-source"),
        Arc::new(WedgedVolume::new("WedgedSource")) as Arc<dyn Volume>,
    );
    engine.volumes().register(
        &test_volume_id("wedged-dest"),
        Arc::new(WedgedVolume::new("WedgedDest")) as Arc<dyn Volume>,
    );
    let cancelling: crate::Operations = (*engine).clone();
    tokio::spawn(async move {
        // allowed-test-sleep: the canceller's head start, so the check is mid-leg when the cancel lands.
        tokio::time::sleep(Duration::from_millis(50)).await;
        cancelling.cancel_conflict_check("dialog-check");
    });

    let started = std::time::Instant::now();
    let outcome = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(Duration::from_secs(30)),
            String::from("dialog-check"),
            test_volume_id(&String::from("wedged-dest")),
            vec![input("holiday.mov")],
            String::from("/incoming"),
            Some(test_volume_id(&String::from("wedged-source"))),
            Some(crate::testing::app_paths_of([String::from("/media/holiday.mov")])),
        )
        .await;

    assert!(matches!(outcome, Err(VolumeScanError::Cancelled)), "got {outcome:?}");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "took {:?}",
        started.elapsed()
    );
}

/// The dialog mints the check's id, so its cancel can land before the check's
/// IPC (which carries every source path). The late check stops at once.
#[tokio::test]
async fn a_check_whose_cancel_arrived_first_stops_at_once() {
    let engine = TestOperations::new();
    engine.volumes().register(
        &test_volume_id("wedged-dest"),
        Arc::new(WedgedVolume::new("WedgedDest")) as Arc<dyn Volume>,
    );
    engine.cancel_conflict_check("early");

    let outcome = engine
        .scan_volume_for_conflicts_within(
            Deadline::new(Duration::from_secs(30)),
            String::from("early"),
            test_volume_id(&String::from("wedged-dest")),
            vec![input("holiday.mov")],
            String::from("/incoming"),
            None,
            None,
        )
        .await;

    assert!(matches!(outcome, Err(VolumeScanError::Cancelled)), "got {outcome:?}");
}
