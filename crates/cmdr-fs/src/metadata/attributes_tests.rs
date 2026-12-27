use super::{AttributeChange, AttributeModel, AttributeState, AttributeValues, BitChange, DosAttributes, MODE_BITS};
use crate::metadata::UserFlags;
use crate::volume::EntryKind;

fn item(kind: EntryKind, mode: u32) -> AttributeState {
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

fn file(mode: u32) -> AttributeState {
    item(EntryKind::File, mode)
}

fn folder(mode: u32) -> AttributeState {
    item(EntryKind::Directory, mode)
}

#[test]
fn a_touched_bit_changes_and_every_other_bit_stays() {
    let group_read_off = AttributeChange::NONE.with_mode(0o040, BitChange::Off);
    assert_eq!(group_read_off.target(&file(0o644)).mode, Some(0o604));
    assert_eq!(
        group_read_off.target(&file(0o600)).mode,
        Some(0o600),
        "a 600 file has no group read to clear: the two files keep their difference"
    );
    let setuid_on = AttributeChange::NONE.with_mode(0o4000, BitChange::On);
    assert_eq!(setuid_on.target(&file(0o755)).mode, Some(0o4755));
}

#[test]
fn a_bit_set_twice_keeps_only_the_last_word() {
    let change = AttributeChange::NONE
        .with_mode(0o070, BitChange::On)
        .with_mode(0o010, BitChange::Off);
    assert_eq!(change.mode_bit(0o040), BitChange::On);
    assert_eq!(change.mode_bit(0o010), BitChange::Off, "never both on and off");
    assert_eq!(change.target(&file(0o600)).mode, Some(0o660));
    let back_to_keep = change.with_mode(0o010, BitChange::Keep);
    assert_eq!(back_to_keep.mode_bit(0o010), BitChange::Keep);
    assert_eq!(back_to_keep.target(&file(0o611)).mode, Some(0o671));
}

#[test]
fn mode_bits_past_the_twelve_are_never_touched() {
    let change = AttributeChange::NONE.with_mode(u32::MAX, BitChange::On);
    assert_eq!(change.target(&file(0)).mode, Some(MODE_BITS));
}

#[test]
fn smart_execute_sets_x_on_folders_and_on_files_that_already_have_one() {
    let all_x = AttributeChange::NONE
        .with_mode(0o111, BitChange::On)
        .with_smart_execute(true);
    assert_eq!(
        all_x.target(&file(0o644)).mode,
        Some(0o644),
        "a file without x stays without"
    );
    assert_eq!(
        all_x.target(&file(0o744)).mode,
        Some(0o755),
        "a file with any x gets all three"
    );
    assert_eq!(
        all_x.target(&folder(0o600)).mode,
        Some(0o711),
        "a folder always gets it"
    );

    let plain_x = all_x.with_smart_execute(false);
    assert_eq!(plain_x.target(&file(0o644)).mode, Some(0o755));
}

#[test]
fn smart_execute_never_holds_back_a_clear() {
    let x_off = AttributeChange::NONE
        .with_mode(0o111, BitChange::Off)
        .with_smart_execute(true);
    assert_eq!(x_off.target(&file(0o755)).mode, Some(0o644));
    assert_eq!(x_off.target(&folder(0o755)).mode, Some(0o644));
}

#[test]
fn smart_execute_leaves_the_rest_of_the_change_alone_on_a_file_without_x() {
    let change = AttributeChange::NONE
        .with_mode(0o111 | 0o020, BitChange::On)
        .with_smart_execute(true);
    assert_eq!(change.target(&file(0o644)).mode, Some(0o664));
}

#[test]
fn dos_read_only_never_lands_on_a_folder() {
    let read_only_on = AttributeChange::NONE.with_dos(DosAttributes::READ_ONLY | DosAttributes::HIDDEN, BitChange::On);
    assert_eq!(
        read_only_on.target(&file(0)).dos,
        DosAttributes::READ_ONLY | DosAttributes::HIDDEN
    );
    assert_eq!(read_only_on.target(&folder(0)).dos, DosAttributes::HIDDEN);

    let customized = AttributeState {
        dos: DosAttributes::READ_ONLY,
        ..folder(0)
    };
    let read_only_off = AttributeChange::NONE.with_dos(DosAttributes::READ_ONLY, BitChange::Off);
    assert_eq!(
        read_only_off.target(&customized).dos,
        DosAttributes::READ_ONLY,
        "a folder's read-only bit is Explorer's customization marker: kept as it is"
    );
}

#[test]
fn flags_toggle_and_keep_what_the_change_doesnt_name() {
    let locked_hidden = AttributeState {
        flags: UserFlags::LOCKED | UserFlags::NO_DUMP,
        ..file(0o644)
    };
    let change = AttributeChange::NONE
        .with_flags(UserFlags::LOCKED, BitChange::Off)
        .with_flags(UserFlags::HIDDEN, BitChange::On);
    assert_eq!(
        change.target(&locked_hidden).flags,
        UserFlags::HIDDEN | UserFlags::NO_DUMP
    );
}

#[test]
fn a_link_is_never_a_target() {
    let link = item(EntryKind::Symlink, 0o755);
    let change = AttributeChange::NONE.with_mode(0o777, BitChange::Off);
    assert_eq!(change.target(&link), link);
    assert!(change.is_noop_for(&link));
}

#[test]
fn an_item_without_a_mode_keeps_none() {
    let no_mode = AttributeState { mode: None, ..file(0) };
    let change = AttributeChange::NONE.with_mode(0o700, BitChange::On);
    assert_eq!(change.target(&no_mode).mode, None);
}

#[test]
fn a_change_that_lands_nothing_new_is_a_noop() {
    let group_write_off = AttributeChange::NONE.with_mode(0o020, BitChange::Off);
    assert!(group_write_off.is_noop_for(&file(0o644)));
    assert!(!group_write_off.is_noop_for(&file(0o664)));
    assert!(AttributeChange::NONE.is_noop_for(&file(0o664)));
    assert!(AttributeChange::NONE.is_empty());
    assert!(!group_write_off.is_empty());
}

#[test]
fn restricting_to_a_model_drops_what_it_doesnt_cover() {
    let change = AttributeChange::NONE
        .with_mode(0o700, BitChange::On)
        .with_flags(UserFlags::HIDDEN, BitChange::On)
        .with_dos(DosAttributes::ARCHIVE, BitChange::Off);
    let posix = change.restricted_to(&AttributeModel::POSIX);
    assert_eq!(posix.mode_bit(0o400), BitChange::On);
    assert_eq!(posix.flag(UserFlags::HIDDEN), BitChange::Keep);
    assert_eq!(posix.dos_attribute(DosAttributes::ARCHIVE), BitChange::Keep);
    let dos = change.restricted_to(&AttributeModel::DOS);
    assert_eq!(dos.mode_bit(0o400), BitChange::Keep);
    assert_eq!(dos.dos_attribute(DosAttributes::ARCHIVE), BitChange::Off);
    assert!(
        AttributeChange::NONE
            .with_flags(UserFlags::HIDDEN, BitChange::On)
            .restricted_to(&AttributeModel::POSIX)
            .is_empty()
    );
}

#[test]
fn dos_attributes_round_trip_the_windows_word_and_ignore_the_rest() {
    const DIRECTORY: u32 = 0x10;
    const OFFLINE: u32 = 0x1000;
    let word = 0x1 | 0x2 | 0x4 | 0x20 | DIRECTORY | OFFLINE;
    assert_eq!(DosAttributes::from_windows_word(word), DosAttributes::ALL);
    assert_eq!(DosAttributes::ALL.windows_word(), 0x27);
    assert_eq!(
        DosAttributes::from_windows_word(DIRECTORY | OFFLINE),
        DosAttributes::NONE
    );
    assert_eq!(DosAttributes::ARCHIVE.windows_word(), 0x20);
}

#[test]
fn an_items_values_are_what_a_write_lands_and_nothing_else() {
    let locked_file = AttributeState {
        flags: UserFlags::LOCKED,
        has_acl: true,
        ..file(0o644)
    };
    let values = AttributeValues {
        mode: Some(0o600),
        flags: UserFlags::HIDDEN,
        dos: DosAttributes::ARCHIVE,
    };
    let landed = locked_file.with_values(values);
    assert_eq!(landed.values(), values);
    assert_eq!(landed.kind, EntryKind::File, "what the item is stays");
    assert!(landed.has_acl, "the facts a write never lands stay");
    assert!(
        !landed.same_attributes(&locked_file),
        "two items differing in a value read different"
    );
}

#[test]
fn the_write_guard_refuses_a_link_another_node_and_a_class_the_model_doesnt_cover() {
    use super::AttributeRefusal;
    use crate::file_identity::FileId;

    let current = AttributeState {
        identity: Some(FileId::from_stored(1, 7)),
        ..file(0o644)
    };
    let chmod = AttributeState {
        mode: Some(0o600),
        ..current
    };
    assert!(current.refusal_before_writing(&chmod, &AttributeModel::POSIX).is_none());

    let link = item(EntryKind::Symlink, 0o777);
    assert!(matches!(
        link.refusal_before_writing(&link, &AttributeModel::POSIX),
        Some(AttributeRefusal::Link)
    ));

    let elsewhere = AttributeState {
        identity: Some(FileId::from_stored(1, 8)),
        ..chmod
    };
    assert!(matches!(
        current.refusal_before_writing(&elsewhere, &AttributeModel::POSIX),
        Some(AttributeRefusal::NotTheScannedItem)
    ));
    let no_identity = AttributeState {
        identity: None,
        ..chmod
    };
    assert!(
        current
            .refusal_before_writing(&no_identity, &AttributeModel::POSIX)
            .is_none(),
        "a target with no node number has nothing to compare"
    );

    let hidden = AttributeState {
        dos: DosAttributes::HIDDEN,
        ..current
    };
    assert!(matches!(
        current.refusal_before_writing(&hidden, &AttributeModel::POSIX),
        Some(AttributeRefusal::Volume(crate::volume::VolumeError::NotSupported))
    ));
    assert!(matches!(
        current.refusal_before_writing(&chmod, &AttributeModel::DOS),
        Some(AttributeRefusal::Volume(crate::volume::VolumeError::NotSupported))
    ));
    let locked = AttributeState {
        flags: UserFlags::LOCKED,
        ..current
    };
    let hidden_only = AttributeModel {
        flags: UserFlags::HIDDEN,
        ..AttributeModel::POSIX
    };
    assert!(
        current.refusal_before_writing(&locked, &hidden_only).is_some(),
        "a flag outside the model's set refuses"
    );
    assert!(
        current.refusal_before_writing(&current, &AttributeModel::DOS).is_none(),
        "a target the item already reads changes no class"
    );
}
