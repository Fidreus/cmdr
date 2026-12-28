//! Every bit pattern decodes to a backend-table row, and the wrapper stack the
//! harness hands the engine answers exactly as that row says.

use std::collections::BTreeSet;
use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::volume::{ConnectionState, RenameWork, Volume};

use super::{Backend, Pair, Personality, RowWindow, Session, WINDOWS};
use crate::fuzzing::scripted_volume::{CallTrace, Side};
use crate::transfer::capability_answers_test_support::answers_of;

/// Every personality some u16 decodes to, in a stable order.
fn every_personality() -> Vec<Personality> {
    let mut seen = BTreeSet::new();
    (0..=u16::MAX)
        .map(Personality::normalize)
        .filter(|p| seen.insert(p.encode()))
        .collect()
}

#[test]
fn normalize_is_total_and_idempotent_over_every_u16() {
    for bits in 0..=u16::MAX {
        let personality = Personality::normalize(bits);
        assert_eq!(
            Personality::normalize(personality.encode()),
            personality,
            "bits {bits:#018b}"
        );
        // Encoding keeps only what was read: no bit outside the input's.
        assert_eq!(personality.encode() & !bits, 0, "bits {bits:#018b}");
    }
}

#[test]
fn a_knob_appears_only_on_a_row_that_varies_it() {
    for p in every_personality() {
        let row = p.backend().row();
        if p.single_shot_writes() {
            assert!(row.may_write_single_shot, "{p:?}");
        }
        if p.session() != Session::Plain {
            assert!(row.has_session, "{p:?}");
        }
        if p.renames_fail() {
            assert!(!row.object_store_renames, "{p:?}");
        }
        match row.window {
            RowWindow::Local => assert_eq!(p.remote_window(), None, "{p:?}"),
            RowWindow::Fixed(window) => assert_eq!(p.remote_window(), Some(window), "{p:?}"),
            RowWindow::Setting => assert!(WINDOWS.contains(&p.remote_window().unwrap()), "{p:?}"),
        }
    }
    // Every row is drawn, and every knob a row varies is drawn on it.
    let drawn: BTreeSet<Backend> = every_personality().iter().map(|p| p.backend()).collect();
    assert_eq!(drawn.len(), Backend::ALL.len());
}

/// Builds `p`'s stack and asserts every answer the engine reads is the row's.
async fn assert_stack_answers_as_its_row(p: Personality) {
    let row = p.backend().row();
    let trace = Arc::new(CallTrace::default());
    let stack = p.stack(p.store("test_side_a"), Side::A, &trace);
    let volume: &dyn Volume = stack.volume.as_ref();

    // The wrappers add nothing: the stack answers as the double under it, with
    // the two session calls aside when the session starts down.
    let mut answers = answers_of(volume).await;
    let store = answers_of(stack.store.as_ref()).await;
    if p.session() == (Session::Outage { starts_down: true }) {
        assert_eq!(answers.rename_work, None, "{p:?}: a down session refuses");
        answers.rename_work = store.rename_work;
        answers.presence_of_the_root = store.presence_of_the_root;
    }
    assert_eq!(answers, store, "{p:?}");

    // And the double answers as the row says.
    assert_eq!(answers.backend_kind, row.kind, "{p:?}");
    assert_eq!(answers.operations_are_local, !row.remote, "{p:?}");
    if let Some(window) = p.remote_window() {
        assert_eq!(answers.max_concurrent_ops, window, "{p:?}");
        let deletes = if row.overlaps_deletes { window } else { 1 };
        assert_eq!(answers.max_concurrent_deletes.get(), deletes, "{p:?}");
    }
    assert_eq!(answers.atomic_replace_rename, row.atomic_replace_rename, "{p:?}");
    assert_eq!(answers.copy_within, row.copy_within, "{p:?}");
    assert_eq!(answers.copies_from_itself, row.copy_within, "{p:?}");
    assert_eq!(answers.publishes_writes_whole, row.publishes_whole, "{p:?}");
    assert_eq!(answers.renames_can_copy, row.object_store_renames, "{p:?}");
    // The top can't be renamed anywhere, so every row asks one call for it;
    // a folder under it is read with the fault knobs below.
    assert_eq!(answers.rename_work, Some(RenameWork::OneCall), "{p:?}");
    assert_eq!(answers.cut_off_write_may_land_late, row.late_landing, "{p:?}");
    assert_eq!(
        answers.create_directory_errors_on_existing_dir, !row.sibling_duplicates,
        "{p:?}"
    );
    assert_eq!(answers.composes_new_names, row.composed_new_names, "{p:?}");
    assert_eq!(answers.unknown_length_writes, row.unknown_length_writes, "{p:?}");
    assert_eq!(answers.continues_writes, row.continuable_writes, "{p:?}");
    assert_eq!(answers.single_shot, p.single_shot_writes(), "{p:?}");
    assert!(
        !answers.local_fs_access,
        "{p:?}: a zip's parent must take the remote edit"
    );
    assert_eq!(
        answers.local_path, None,
        "{p:?}: a local path would hand the pair to the local engine"
    );

    // The session's answers.
    let expected_state = match p.session() {
        _ if !row.has_session => None,
        Session::Plain | Session::Outage { starts_down: false } => Some(ConnectionState::Direct),
        Session::Outage { starts_down: true } => Some(ConnectionState::Disconnected),
    };
    assert_eq!(volume.connection_state(), expected_state, "{p:?}");
    assert_eq!(stack.outage.is_some(), p.session() != Session::Plain, "{p:?}");
    assert_eq!(
        volume.lane_key(),
        stack.store.lane_key(),
        "{p:?}: the lane is the side's own"
    );

    // The fault knobs, through the whole stack (a down session would refuse
    // first, so those are read with it up).
    if p.session() != (Session::Outage { starts_down: true }) {
        volume
            .create_file(app_path!("/notes.txt"), b"test_bytes_1")
            .await
            .unwrap();
        let renamed = volume
            .rename(app_path!("/notes.txt"), app_path!("/renamed.txt"), false)
            .await;
        volume.create_directory(app_path!("/album")).await.unwrap();
        let folder_by_copy = volume.rename_work(app_path!("/album")).await.unwrap() == RenameWork::CopyThenDelete;
        assert_eq!(folder_by_copy, row.object_store_renames, "{p:?}");
        // An object store's rename is a copy then a delete, so a refused
        // delete fails it, both names holding the bytes.
        let refuses = if row.object_store_renames {
            p.deletes_fail()
        } else {
            p.renames_fail()
        };
        assert_eq!(renamed.is_err(), refuses, "{p:?}: {renamed:?}");
        volume
            .create_file(app_path!("/doomed.txt"), b"test_bytes_2")
            .await
            .unwrap();
        let deleted = volume.delete(app_path!("/doomed.txt")).await;
        assert_eq!(deleted.is_err(), p.deletes_fail(), "{p:?}: {deleted:?}");
    }
}

#[tokio::test]
async fn every_personality_stack_answers_as_its_table_row() {
    let personalities = every_personality();
    // Local 4 (the two fault knobs), SMB 96 (four windows, single-shot, three
    // sessions, faults), SFTP, WebDAV, NFS, and ADB 48 each, S3 24 (no rename
    // to refuse), MTP 4.
    assert_eq!(personalities.len(), 320);
    for p in personalities {
        assert_stack_answers_as_its_row(p).await;
    }
}

#[test]
fn a_pair_never_has_two_local_disks_and_a_same_volume_pair_is_never_one() {
    let some_bits = (0..1024u16).step_by(3);
    for a in some_bits.clone() {
        for b in some_bits.clone() {
            for same_volume in [false, true] {
                let pair = Pair::normalize(a, b, same_volume);
                match pair {
                    Pair::Two(a, b) => {
                        assert!(!same_volume);
                        assert!(
                            a.backend() != Backend::Local || b.backend() != Backend::Local,
                            "{pair:?}"
                        );
                    }
                    Pair::Same(a) => {
                        assert!(same_volume);
                        assert_ne!(a.backend(), Backend::Local, "{pair:?}");
                    }
                }
                let (a, b, same_volume) = pair.encode();
                assert_eq!(Pair::normalize(a, b, same_volume), pair, "{pair:?}");
            }
        }
    }
}

#[test]
fn a_second_local_disk_plays_smb_with_its_knobs_kept() {
    let local = Backend::Local as u16;
    let deletes_fail = 1 << 8;
    let Pair::Two(a, b) = Pair::normalize(local, local | deletes_fail, false) else {
        panic!("two volumes");
    };
    assert_eq!(a.backend(), Backend::Local);
    assert_eq!(b.backend(), Backend::Smb);
    assert!(b.deletes_fail());
    let Pair::Same(same) = Pair::normalize(local, 0, true) else {
        panic!("one volume");
    };
    assert_eq!(same.backend(), Backend::Smb);
}
