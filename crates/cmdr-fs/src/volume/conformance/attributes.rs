//! What `Volume`'s "Change attributes" methods promise, on every backend that implements
//! them (`supports_attribute_changes`). Each assertion takes seeded paths in a writable
//! folder the cell made; what changes is chosen from the model the path offers, so a
//! POSIX backend is asked about modes and a DOS one about attributes.

use crate::app_path::AppPath;
use crate::file_identity::FileId;
use crate::metadata::{
    AttributeChange, AttributeModel, AttributeModelAnswer, AttributeRefusal, AttributeState, BitChange, DosAttributes,
    UserFlags,
};
use crate::volume::{EntryKind, Volume, VolumeError};

async fn model_at(volume: &dyn Volume, path: &AppPath) -> AttributeModel {
    assert!(
        volume.supports_attribute_changes(),
        "this contract is for a backend that claims attribute changes"
    );
    match volume.attribute_model_at(path).await {
        AttributeModelAnswer::Available(model) => model,
        AttributeModelAnswer::Unavailable(why) => panic!("the fixture offers no attribute change: {why:?}"),
    }
}

async fn read(volume: &dyn Volume, path: &AppPath) -> AttributeState {
    volume
        .read_attributes(path)
        .await
        .unwrap_or_else(|e| panic!("{} reads: {e:?}", path.wire()))
}

async fn write(volume: &dyn Volume, path: &AppPath, target: &AttributeState) -> AttributeState {
    volume
        .write_attributes(path, target)
        .await
        .unwrap_or_else(|e| panic!("{} takes the write: {e:?}", path.wire()))
}

/// Whether `bit` should go on or off to flip it on `current`.
fn flipped(on: bool) -> BitChange {
    if on { BitChange::Off } else { BitChange::On }
}

/// A change that flips one harmless bit of each class `model` covers on `current`: group
/// write, Hidden, Archive. Never one that takes the owner's own access or locks the item.
fn flip_one_of_each(model: &AttributeModel, current: &AttributeState) -> AttributeChange {
    let mut change = AttributeChange::NONE;
    if model.mode
        && let Some(mode) = current.mode
    {
        change = change.with_mode(0o020, flipped(mode & 0o020 != 0));
    }
    if model.flags.contains(UserFlags::HIDDEN) {
        change = change.with_flags(UserFlags::HIDDEN, flipped(current.flags.contains(UserFlags::HIDDEN)));
    }
    if model.dos.contains(DosAttributes::ARCHIVE) {
        change = change.with_dos(
            DosAttributes::ARCHIVE,
            flipped(current.dos.contains(DosAttributes::ARCHIVE)),
        );
    }
    change
}

/// A write lands exactly its target, answers what the item then reads, and a second write
/// puts the first state back. `file` is a plain file the cell made.
pub async fn assert_attributes_round_trip(volume: &dyn Volume, file: &AppPath) {
    let model = model_at(volume, file).await;
    let before = read(volume, file).await;
    assert_eq!(before.kind, EntryKind::File, "the fixture is a file");
    let change = flip_one_of_each(&model, &before);
    assert!(!change.is_noop_for(&before), "the model covers something to flip");
    let target = change.target(&before);

    let written = write(volume, file, &target).await;
    assert!(
        written.same_attributes(&target),
        "the write lands its exact target: {written:?} vs {target:?}"
    );
    assert!(
        read(volume, file).await.same_attributes(&written),
        "what the write answered is what the item reads"
    );

    write(volume, file, &before).await;
    assert!(
        read(volume, file).await.same_attributes(&before),
        "writing the first state puts it back"
    );
}

/// A change touches only its bits: two items that differ in an untouched bit keep their
/// difference. `a` and `b` are plain files the cell made.
pub async fn assert_a_change_keeps_each_items_other_bits(volume: &dyn Volume, a: &AppPath, b: &AppPath) {
    let model = model_at(volume, a).await;
    if model.mode {
        write(
            volume,
            a,
            &AttributeState {
                mode: Some(0o644),
                ..read(volume, a).await
            },
        )
        .await;
        write(
            volume,
            b,
            &AttributeState {
                mode: Some(0o600),
                ..read(volume, b).await
            },
        )
        .await;
        let group_read_off = AttributeChange::NONE.with_mode(0o040, BitChange::Off);
        for path in [a, b] {
            let current = read(volume, path).await;
            write(volume, path, &group_read_off.target(&current)).await;
        }
        assert_eq!(read(volume, a).await.mode, Some(0o604), "g-r takes 644 to 604");
        assert_eq!(read(volume, b).await.mode, Some(0o600), "and leaves 600 as it was");
    }
    let hidden = if model.dos.contains(DosAttributes::HIDDEN) {
        Some(AttributeChange::NONE.with_dos(DosAttributes::HIDDEN, BitChange::On))
    } else if model.flags.contains(UserFlags::HIDDEN) {
        Some(AttributeChange::NONE.with_flags(UserFlags::HIDDEN, BitChange::On))
    } else {
        None
    };
    let other = if model.dos.contains(DosAttributes::ARCHIVE) {
        Some(AttributeChange::NONE.with_dos(DosAttributes::ARCHIVE, BitChange::Off))
    } else if model.mode {
        Some(AttributeChange::NONE.with_mode(0o004, BitChange::On))
    } else {
        None
    };
    if let (Some(hidden), Some(other)) = (hidden, other) {
        let current = read(volume, a).await;
        write(volume, a, &hidden.target(&current)).await;
        let hidden_before = (read(volume, a).await, read(volume, b).await);
        for path in [a, b] {
            let current = read(volume, path).await;
            write(volume, path, &other.target(&current)).await;
        }
        let hidden_after = (read(volume, a).await, read(volume, b).await);
        assert_eq!(
            (hidden_after.0.flags, hidden_after.0.dos.contains(DosAttributes::HIDDEN)),
            (
                hidden_before.0.flags,
                hidden_before.0.dos.contains(DosAttributes::HIDDEN)
            ),
            "the hidden item stays hidden"
        );
        assert_eq!(
            (hidden_after.1.flags, hidden_after.1.dos.contains(DosAttributes::HIDDEN)),
            (
                hidden_before.1.flags,
                hidden_before.1.dos.contains(DosAttributes::HIDDEN)
            ),
            "the other one stays as it was"
        );
    }
}

/// A write never reaches through a link: one at `link` refuses as `Link`, untouched, and
/// `pointed_at_path` (what the link points at) keeps its state. `link` reads as the link itself.
pub async fn assert_attributes_never_follow_a_link(volume: &dyn Volume, link: &AppPath, pointed_at_path: &AppPath) {
    let model = model_at(volume, pointed_at_path).await;
    let pointed_at = read(volume, pointed_at_path).await;
    let link_state = read(volume, link).await;
    assert_eq!(link_state.kind, EntryKind::Symlink, "a link reads as the link");
    // Crafted by hand: `AttributeChange::target` refuses to touch a link at all.
    let flips = flip_one_of_each(&model, &pointed_at).target(&pointed_at);
    let through = AttributeState {
        mode: flips.mode,
        flags: flips.flags,
        dos: flips.dos,
        ..link_state
    };
    let refused = volume
        .write_attributes(link, &through)
        .await
        .expect_err("a write at a link refuses");
    assert!(matches!(refused.refusal, AttributeRefusal::Link), "{refused:?}");
    assert!(refused.resulted.is_none(), "untouched");
    assert!(
        read(volume, pointed_at_path).await.same_attributes(&pointed_at),
        "the link's target is untouched"
    );
    assert!(
        read(volume, link).await.same_attributes(&link_state),
        "and so is the link"
    );
}

/// A missing path reads `NotFound` and refuses a write as `NotFound`, creating nothing.
pub async fn assert_attributes_of_a_missing_path_are_not_found(volume: &dyn Volume, missing: &AppPath, file: &AppPath) {
    assert!(matches!(
        volume.read_attributes(missing).await,
        Err(VolumeError::NotFound(_))
    ));
    let some_state = read(volume, file).await;
    let refused = volume
        .write_attributes(
            missing,
            &AttributeState {
                identity: None,
                ..some_state
            },
        )
        .await
        .expect_err("nothing to write to");
    assert!(
        matches!(refused.refusal, AttributeRefusal::Volume(VolumeError::NotFound(_))),
        "{refused:?}"
    );
    assert!(refused.resulted.is_none());
    assert!(!volume.exists(missing).await, "a refused write creates nothing");
}

/// A target computed from one node never lands on another: a write whose `identity`
/// differs from the item's refuses as `NotTheScannedItem`, untouched. A backend with no node
/// number has nothing to compare, so the cell checks nothing there.
pub async fn assert_a_write_refuses_a_different_item(volume: &dyn Volume, file: &AppPath) {
    let model = model_at(volume, file).await;
    let before = read(volume, file).await;
    let Some(identity) = before.identity else {
        return;
    };
    let stranger = FileId::from_stored(u64::MAX, u128::from(u64::MAX));
    assert_ne!(identity, stranger, "the stand-in names some other node");
    let target = AttributeState {
        identity: Some(stranger),
        ..flip_one_of_each(&model, &before).target(&before)
    };
    let refused = volume
        .write_attributes(file, &target)
        .await
        .expect_err("another node's target refuses");
    assert!(
        matches!(refused.refusal, AttributeRefusal::NotTheScannedItem),
        "{refused:?}"
    );
    assert!(read(volume, file).await.same_attributes(&before), "untouched");
}
