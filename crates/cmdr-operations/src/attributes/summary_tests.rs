//! The Change attributes dialog's summary: mixed bits, intersected models, links, items left
//! out, and the pure fold behind it.

use cmdr_fs::testing::test_volume_id;
use std::path::Path;

use cmdr_fs::metadata::{
    AttributeModel, AttributeModelAnswer, AttributeState, AttributesUnavailable, DosAttributes, UserFlags,
};
use cmdr_fs::volume::{EntryKind, Volume as _};
use tokio_util::sync::CancellationToken;

use super::super::test_support::{Rig, VOLUME_ID, app, store};
use super::{AttributesSummary, BitSummary, Fold, Read};

async fn summary_of(rig: &Rig, paths: &[&str]) -> AttributesSummary {
    rig.engine
        .attributes_summary(
            &test_volume_id(VOLUME_ID),
            paths.iter().map(|p| app(p)).collect(),
            &CancellationToken::new(),
        )
        .await
        .expect("a registered volume")
}

fn state(kind: EntryKind, mode: u32) -> AttributeState {
    AttributeState {
        mode: Some(mode),
        flags: UserFlags::NONE,
        dos: DosAttributes::NONE,
        kind,
        has_acl: false,
        system_locked: false,
        identity: None,
        owner: None,
    }
}

/// Two files whose modes differ show the shared bits on and the differing ones mixed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn differing_modes_show_the_shared_bits_on_and_the_rest_mixed() {
    let rig = Rig::new();
    rig.file("/a.txt", 0o644).await;
    rig.file("/b.txt", 0o600).await;

    let summary = summary_of(&rig, &["/a.txt", "/b.txt"]).await;

    assert_eq!(summary.files, 2);
    assert_eq!(summary.folders, 0);
    assert!(summary.can_change_mode);
    assert_eq!(summary.mode_on, 0o600);
    assert_eq!(summary.mode_mixed, 0o044);
    assert_eq!(summary.unavailable, None);
}

/// A link is counted and never read through: its target's bits stay out of the summary.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_is_counted_and_its_target_stays_out() {
    let rig = Rig::new();
    rig.file("/a.txt", 0o600).await;
    rig.file("/target.txt", 0o777).await;
    rig.store.plant_symlink(Path::new("/link"), Path::new("/target.txt"));

    let summary = summary_of(&rig, &["/a.txt", "/link"]).await;

    assert_eq!(summary.links, 1);
    assert_eq!(summary.files, 1);
    assert_eq!(summary.mode_on, 0o600);
    assert_eq!(summary.mode_mixed, 0);
}

/// Items on a filesystem where nothing can change are left out while others can change;
/// alone, they make the whole selection unavailable.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn items_where_nothing_can_change_are_left_out_or_make_it_unavailable() {
    let store = store().with_attribute_model_under(
        "/stick",
        AttributeModelAnswer::Unavailable(AttributesUnavailable::NoPermissionsOnThisFilesystem),
    );
    let rig = Rig::over(store, |volume| volume);
    rig.store.create_directory(&app("/stick")).await.expect("a folder");
    rig.file_as_made("/stick/a.txt").await;
    rig.file("/b.txt", 0o644).await;

    let mixed = summary_of(&rig, &["/stick/a.txt", "/b.txt"]).await;
    assert_eq!(mixed.unavailable, None);
    assert_eq!(mixed.left_out, 1);
    assert_eq!(
        mixed.left_out_reason,
        Some(AttributesUnavailable::NoPermissionsOnThisFilesystem)
    );
    assert_eq!(mixed.files, 1);

    let alone = summary_of(&rig, &["/stick/a.txt"]).await;
    assert_eq!(
        alone.unavailable,
        Some(AttributesUnavailable::NoPermissionsOnThisFilesystem)
    );
    assert_eq!(alone.left_out, 0);
    assert_eq!(alone.files, 0);
}

/// Where the items' models differ, the summary offers what every one of them takes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn differing_models_intersect() {
    let store = store().with_attribute_model_under("/posix", AttributeModelAnswer::Available(AttributeModel::POSIX));
    let rig = Rig::over(store, |volume| volume);
    rig.store.create_directory(&app("/posix")).await.expect("a folder");
    rig.file("/posix/a.txt", 0o644).await;
    rig.file("/b.txt", 0o644).await;

    let summary = summary_of(&rig, &["/posix/a.txt", "/b.txt"]).await;

    assert!(summary.can_change_mode);
    assert!(!summary.can_change_locked);
    assert!(!summary.can_change_hidden);
    assert!(!summary.can_change_dos);
}

/// A gone item is counted unreadable and left out of the bits.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gone_item_is_counted_unreadable() {
    let rig = Rig::new();
    rig.file("/a.txt", 0o644).await;

    let summary = summary_of(&rig, &["/a.txt", "/gone.txt"]).await;

    assert_eq!(summary.unreadable, 1);
    assert_eq!(summary.files, 1);
    assert_eq!(summary.mode_on, 0o644);
}

/// A volume that isn't registered (it left) answers nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unregistered_volume_answers_nothing() {
    let rig = Rig::new();

    let summary = rig
        .engine
        .attributes_summary(
            &test_volume_id("not-registered"),
            vec![app("/a.txt")],
            &CancellationToken::new(),
        )
        .await;

    assert!(summary.is_none());
}

/// A cancelled summary (the dialog closed) answers nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_summary_answers_nothing() {
    let rig = Rig::new();
    rig.file("/a.txt", 0o644).await;
    let cancel = CancellationToken::new();
    cancel.cancel();

    let summary = rig
        .engine
        .attributes_summary(&test_volume_id(VOLUME_ID), vec![app("/a.txt")], &cancel)
        .await;

    assert!(summary.is_none());
}

/// DOS read-only folds over files only; the other attributes and the flags over every item.
#[test]
fn dos_read_only_folds_over_files_only() {
    let mut fold = Fold::default();
    let mut file = state(EntryKind::File, 0o644);
    file.dos = DosAttributes::READ_ONLY | DosAttributes::ARCHIVE;
    file.flags = UserFlags::LOCKED;
    let mut folder = state(EntryKind::Directory, 0o755);
    folder.dos = DosAttributes::ARCHIVE;
    fold.add(Read::Counted(file, AttributeModel::DOS));
    fold.add(Read::Counted(folder, AttributeModel::DOS));

    let summary = fold.finish(None);

    assert_eq!(summary.dos_read_only, Some(BitSummary::On));
    assert_eq!(summary.dos_archive, BitSummary::On);
    assert_eq!(summary.dos_hidden, BitSummary::Off);
    assert_eq!(summary.locked, BitSummary::Mixed);
    assert!(summary.can_change_dos);
}

/// With no file counted, DOS read-only has nothing to say.
#[test]
fn only_folders_leave_dos_read_only_unsaid() {
    let mut fold = Fold::default();
    fold.add(Read::Counted(state(EntryKind::Directory, 0o755), AttributeModel::DOS));

    assert_eq!(fold.finish(None).dos_read_only, None);
}

/// An item without a mode (an SMB share) leaves the mode unchangeable, whatever the model
/// claims.
#[test]
fn no_mode_on_any_item_offers_no_mode() {
    let mut fold = Fold::default();
    let mut item = state(EntryKind::File, 0);
    item.mode = None;
    fold.add(Read::Counted(item, AttributeModel::POSIX));

    assert!(!fold.finish(None).can_change_mode);
}

/// The access list and the system lock surface when any item has them.
#[test]
fn any_access_list_or_system_lock_surfaces() {
    let mut fold = Fold::default();
    let mut item = state(EntryKind::File, 0o644);
    item.has_acl = true;
    item.system_locked = true;
    fold.add(Read::Counted(state(EntryKind::File, 0o644), AttributeModel::POSIX));
    fold.add(Read::Counted(item, AttributeModel::POSIX));

    let summary = fold.finish(None);
    assert!(summary.any_has_acl);
    assert!(summary.any_system_locked);
}
