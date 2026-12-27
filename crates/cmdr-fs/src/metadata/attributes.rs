//! The vocabulary of "Change attributes": what a volume lets a person change on one path
//! ([`AttributeModel`]), what one item wears ([`AttributeState`]), a requested change
//! ([`AttributeChange`]), and how a write that didn't land reports what it left
//! ([`AttributeWriteError`]).
//!
//! Pure data and arithmetic, on every target. The host's own reads and writes are
//! `local_attributes.rs`; each backend answers through `Volume::read_attributes` and
//! `Volume::write_attributes`. Why each write lands an EXACT state, the step order, and the
//! link rule: `crates/cmdr-fs/DETAILS.md` § "Changing attributes".

use std::ops::BitOr;

use super::UserFlags;
use crate::file_identity::FileId;
use crate::volume::{EntryKind, VolumeError};

/// The permission bits a mode change can touch: the nine `rwx` bits plus setuid, setgid,
/// and sticky.
pub const MODE_BITS: u32 = 0o7777;

/// The execute bits of owner, group, and others: what smart execute (`chmod X`) decides on.
const EXECUTE_BITS: u32 = 0o111;

/// A set of the four DOS attributes a person sets on Windows and SMB: a small typed bit set,
/// so nothing outside this file handles a raw attribute word.
// DEFAULT-OK: the empty set says "no DOS attribute", which is what a default means wherever
// one is built: an item wearing none, or a change touching none.
///
/// On the wire (a row's `listedFlags`) it's the raw `u8`: bit 0 Read-only, bit 1 Hidden, bit 2
/// System, bit 3 Archive (the constants below), ❌ never the Windows word.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(transparent)]
pub struct DosAttributes(u8);

impl DosAttributes {
    /// No attribute.
    pub const NONE: Self = Self(0);
    /// `FILE_ATTRIBUTE_READONLY`. On a FILE it's Explorer's Read-only box; on a folder it's
    /// Explorer's customization marker, never a lock, so a change never offers or writes it
    /// there ([`AttributeChange::target`]).
    pub const READ_ONLY: Self = Self(1);
    /// `FILE_ATTRIBUTE_HIDDEN`.
    pub const HIDDEN: Self = Self(1 << 1);
    /// `FILE_ATTRIBUTE_SYSTEM`.
    pub const SYSTEM: Self = Self(1 << 2);
    /// `FILE_ATTRIBUTE_ARCHIVE`.
    pub const ARCHIVE: Self = Self(1 << 3);
    /// All four.
    pub const ALL: Self = Self(0b1111);

    const WORD_BITS: [(DosAttributes, u32); 4] = [
        (Self::READ_ONLY, 0x1),
        (Self::HIDDEN, 0x2),
        (Self::SYSTEM, 0x4),
        (Self::ARCHIVE, 0x20),
    ];

    /// The set's wire bits (see the type docs).
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether the set is empty.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every attribute in `other` is in this set.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The attributes of this set that are also in `other`.
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// This set without the attributes in `other`.
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// This set plus the attributes in `other`.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// The four out of a Windows (and SMB) attribute word; every other bit is ignored.
    pub fn from_windows_word(word: u32) -> Self {
        Self::WORD_BITS
            .iter()
            .filter(|(_, bit)| word & bit != 0)
            .fold(Self::NONE, |set, (attribute, _)| set | *attribute)
    }

    /// This set's bits of a Windows (and SMB) attribute word, and nothing else.
    pub fn windows_word(self) -> u32 {
        Self::WORD_BITS
            .iter()
            .filter(|(attribute, _)| self.contains(*attribute))
            .fold(0, |word, (_, bit)| word | bit)
    }
}

impl BitOr for DosAttributes {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// What a person can change on the items at one path: the per-PATH answer, because the local
/// root spans filesystems (an exFAT stick under `/Volumes` keeps no modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttributeModel {
    /// The POSIX mode (`0o7777`): the nine `rwx` bits, setuid, setgid, and sticky.
    pub mode: bool,
    /// The user flags this filesystem lets a person set here (macOS: Locked and Hidden).
    pub flags: UserFlags,
    /// The DOS attributes this filesystem lets a person set here (Windows, SMB).
    pub dos: DosAttributes,
}

impl AttributeModel {
    /// Nothing: what a write is held to where the path offers no change.
    pub const NONE: Self = Self {
        mode: false,
        flags: UserFlags::NONE,
        dos: DosAttributes::NONE,
    };

    /// The mode alone: a POSIX filesystem with no flags a person sets (Linux, SFTP, NFS).
    pub const POSIX: Self = Self {
        mode: true,
        flags: UserFlags::NONE,
        dos: DosAttributes::NONE,
    };

    /// The four DOS attributes alone (Windows, SMB).
    pub const DOS: Self = Self {
        mode: false,
        flags: UserFlags::NONE,
        dos: DosAttributes::ALL,
    };
}

/// Why a path offers no attribute change. Typed, so the frontend words each; it crosses IPC
/// inside an operation's refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AttributesUnavailable {
    /// The filesystem keeps no permissions (FAT and exFAT on Linux): its driver fakes one mode
    /// for all. macOS offers Hidden there instead.
    NoPermissionsOnThisFilesystem,
    /// A share reached through the OS's own mount (smbfs): connecting to it directly offers
    /// what the server keeps.
    ThroughOsMount,
    /// The volume is mounted read-only (a disk image, the sealed system volume, NTFS on
    /// macOS).
    ReadOnlyVolume,
    /// A filesystem type Cmdr doesn't know how attributes behave on.
    UnknownFilesystem,
    /// This backend keeps nothing a person can change (WebDAV, S3, a phone, an archive).
    NotSupportedHere,
}

/// What [`Volume::attribute_model_at`](crate::volume::Volume::attribute_model_at) answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeModelAnswer {
    /// These classes can change here.
    Available(AttributeModel),
    /// Nothing can change here, and why.
    Unavailable(AttributesUnavailable),
}

/// What one item wears, read without following a link
/// ([`Volume::read_attributes`](crate::volume::Volume::read_attributes)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttributeState {
    /// The permission bits (`0o7777`); `None` where the backend has no mode at all.
    pub mode: Option<u32>,
    /// The user flags the item wears (macOS's `st_flags`, the four Cmdr names).
    pub flags: UserFlags,
    /// The DOS attributes the item wears.
    pub dos: DosAttributes,
    /// What the item is, a link reported as the link.
    pub kind: EntryKind,
    /// The item has an access list (macOS ACL) Cmdr reads but never changes.
    pub has_acl: bool,
    /// The item wears a system flag (`schg`, `sappnd`) only root can clear: read-only facts,
    /// ❌ never written.
    pub system_locked: bool,
    /// Which node it is, so a writer can tell the item it read from one swapped in under the
    /// same name. `None` where the backend has no node number.
    pub identity: Option<FileId>,
    /// Whose it is: read-only facts, ❌ never written. `None` where the backend names no owner.
    pub owner: Option<OwnerIds>,
}

/// The user and group an item belongs to, by the numbers its filesystem keeps: enough to tell
/// whether a replaced file changed hands, ❌ never a name to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerIds {
    /// The owning user's id.
    pub user: u32,
    /// The owning group's id.
    pub group: u32,
}

impl AttributeState {
    /// Whether the classes a write lands (mode, flags, DOS) read the same in both.
    pub fn same_attributes(&self, other: &Self) -> bool {
        self.values() == other.values()
    }

    /// The classes a write lands: mode, flags, and DOS attributes.
    pub fn values(&self) -> AttributeValues {
        AttributeValues {
            mode: self.mode,
            flags: self.flags,
            dos: self.dos,
        }
    }

    /// The guards a backend's write runs on the item it just read (`self`) before any step,
    /// each a refusal that leaves the item untouched: a link (a write never follows one),
    /// another node than `target` was computed from (when both name one), and a change to a
    /// class `model` doesn't cover. `None` lets the write go ahead.
    pub fn refusal_before_writing(&self, target: &Self, model: &AttributeModel) -> Option<AttributeRefusal> {
        if self.kind == EntryKind::Symlink {
            return Some(AttributeRefusal::Link);
        }
        if let (Some(wanted), Some(found)) = (target.identity, self.identity)
            && wanted != found
        {
            return Some(AttributeRefusal::NotTheScannedItem);
        }
        let mode_changes = target.mode.is_some() && target.mode != self.mode;
        let flags_changed = self.flags.without(target.flags) | target.flags.without(self.flags);
        let dos_changed = self.dos.without(target.dos) | target.dos.without(self.dos);
        let covered =
            (model.mode || !mode_changes) && model.flags.contains(flags_changed) && model.dos.contains(dos_changed);
        (!covered).then_some(AttributeRefusal::Volume(VolumeError::NotSupported))
    }

    /// A mode-only backend's write plan (SFTP, NFS), on the item it just read (`self`): the
    /// guards of [`refusal_before_writing`](Self::refusal_before_writing) under
    /// [`AttributeModel::POSIX`], then the mode to send, masked to [`MODE_BITS`]. `Ok(None)`:
    /// the item already wears it, so nothing goes on the wire.
    pub fn mode_to_land(&self, target: &Self) -> Result<Option<u32>, AttributeWriteError> {
        if let Some(refusal) = self.refusal_before_writing(target, &AttributeModel::POSIX) {
            return Err(AttributeWriteError::untouched(refusal));
        }
        Ok(target
            .mode
            .map(|mode| mode & MODE_BITS)
            .filter(|mode| self.mode != Some(*mode)))
    }

    /// This item wearing `values`, everything else (kind, ACL, system lock, identity) as it
    /// is: the target an undo writes back.
    pub fn with_values(self, values: AttributeValues) -> Self {
        Self {
            mode: values.mode,
            flags: values.flags,
            dos: values.dos,
            ..self
        }
    }
}

/// The part of an [`AttributeState`] a write lands and the operation log keeps: the mode,
/// the user flags, and the DOS attributes. Never the item's kind, ACL, system lock, or
/// identity: those are facts a write reads, never changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttributeValues {
    /// The permission bits (`0o7777`); `None` where the backend has no mode at all.
    pub mode: Option<u32>,
    /// The user flags.
    pub flags: UserFlags,
    /// The DOS attributes.
    pub dos: DosAttributes,
}

/// One item's attributes around a change: what it wore before, and what the write LEFT (the
/// re-read result, which may differ from the target: a kernel drops setgid on a group the
/// owner isn't in). The undo writes `before` back only while the item still reads `after`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttributesChange {
    /// The values before the write.
    pub before: AttributeValues,
    /// The values the write left.
    pub after: AttributeValues,
}

/// What a change does to one bit (or a group of bits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitChange {
    /// Leave the bit as each item has it.
    Keep,
    /// Turn it on everywhere.
    On,
    /// Turn it off everywhere.
    Off,
}

/// One bit set's tri-state delta: bits to turn on and bits to turn off. ❗ The two never
/// overlap; [`Toggles::set`] is the only writer and keeps it so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Toggles<T> {
    on: T,
    off: T,
}

/// The bit-set operations [`Toggles`] needs, over the mode word and the two typed sets.
trait Bits: Copy + PartialEq {
    const EMPTY: Self;
    fn or(self, other: Self) -> Self;
    fn minus(self, other: Self) -> Self;
    fn and(self, other: Self) -> Self;
}

impl Bits for u32 {
    const EMPTY: Self = 0;
    fn or(self, other: Self) -> Self {
        self | other
    }
    fn minus(self, other: Self) -> Self {
        self & !other
    }
    fn and(self, other: Self) -> Self {
        self & other
    }
}

impl Bits for UserFlags {
    const EMPTY: Self = UserFlags::NONE;
    fn or(self, other: Self) -> Self {
        self | other
    }
    fn minus(self, other: Self) -> Self {
        self.without(other)
    }
    fn and(self, other: Self) -> Self {
        self.intersection(other)
    }
}

impl Bits for DosAttributes {
    const EMPTY: Self = DosAttributes::NONE;
    fn or(self, other: Self) -> Self {
        self | other
    }
    fn minus(self, other: Self) -> Self {
        self.without(other)
    }
    fn and(self, other: Self) -> Self {
        self.intersection(other)
    }
}

impl<T: Bits> Toggles<T> {
    const KEEP: Self = Self {
        on: T::EMPTY,
        off: T::EMPTY,
    };

    fn set(self, bits: T, change: BitChange) -> Self {
        match change {
            BitChange::Keep => Self {
                on: self.on.minus(bits),
                off: self.off.minus(bits),
            },
            BitChange::On => Self {
                on: self.on.or(bits),
                off: self.off.minus(bits),
            },
            BitChange::Off => Self {
                on: self.on.minus(bits),
                off: self.off.or(bits),
            },
        }
    }

    fn of(self, bit: T) -> BitChange {
        if self.on.and(bit) == bit && bit != T::EMPTY {
            BitChange::On
        } else if self.off.and(bit) == bit && bit != T::EMPTY {
            BitChange::Off
        } else {
            BitChange::Keep
        }
    }

    fn apply(self, current: T) -> T {
        current.or(self.on).minus(self.off)
    }

    fn restricted_to(self, allowed: T) -> Self {
        Self {
            on: self.on.and(allowed),
            off: self.off.and(allowed),
        }
    }

    fn is_empty(self) -> bool {
        self.on == T::EMPTY && self.off == T::EMPTY
    }
}

/// A requested change: per bit `Keep | On | Off` for the mode, the user flags, and the DOS
/// attributes, plus smart execute. Only the touched bits change; every item keeps its own
/// value of the rest, so two files with different modes keep their difference.
///
/// ❗ A bit is never both turned on and off: the fields are private and every builder keeps
/// the two halves apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttributeChange {
    mode: Toggles<u32>,
    flags: Toggles<UserFlags>,
    dos: Toggles<DosAttributes>,
    smart_execute: bool,
}

impl AttributeChange {
    /// Changes nothing.
    pub const NONE: Self = Self {
        mode: Toggles::KEEP,
        flags: Toggles::KEEP,
        dos: Toggles::KEEP,
        smart_execute: false,
    };

    /// This change with every bit of `bits` (masked to [`MODE_BITS`]) set to `change`.
    pub fn with_mode(self, bits: u32, change: BitChange) -> Self {
        Self {
            mode: self.mode.set(bits & MODE_BITS, change),
            ..self
        }
    }

    /// This change with every flag of `flags` set to `change`.
    pub fn with_flags(self, flags: UserFlags, change: BitChange) -> Self {
        Self {
            flags: self.flags.set(flags, change),
            ..self
        }
    }

    /// This change with every attribute of `dos` set to `change`.
    pub fn with_dos(self, dos: DosAttributes, change: BitChange) -> Self {
        Self {
            dos: self.dos.set(dos, change),
            ..self
        }
    }

    /// This change with smart execute (`chmod X`) on or off: an execute bit the change SETS
    /// lands on folders always, and on files only when they already have any execute bit.
    /// Clearing execute applies everywhere either way.
    pub fn with_smart_execute(self, smart_execute: bool) -> Self {
        Self { smart_execute, ..self }
    }

    /// What the change does to the single mode bit `bit`.
    pub fn mode_bit(&self, bit: u32) -> BitChange {
        self.mode.of(bit & MODE_BITS)
    }

    /// What the change does to `flag`.
    pub fn flag(&self, flag: UserFlags) -> BitChange {
        self.flags.of(flag)
    }

    /// What the change does to `attribute`.
    pub fn dos_attribute(&self, attribute: DosAttributes) -> BitChange {
        self.dos.of(attribute)
    }

    /// Whether smart execute is on.
    pub fn smart_execute(&self) -> bool {
        self.smart_execute
    }

    /// Whether the change touches nothing at all.
    pub fn is_empty(&self) -> bool {
        self.mode.is_empty() && self.flags.is_empty() && self.dos.is_empty()
    }

    /// This change without what `model` doesn't cover: no mode bits on a DOS-only path, no
    /// flag the filesystem won't take.
    pub fn restricted_to(self, model: &AttributeModel) -> Self {
        Self {
            mode: self.mode.restricted_to(if model.mode { MODE_BITS } else { 0 }),
            flags: self.flags.restricted_to(model.flags),
            dos: self.dos.restricted_to(model.dos),
            smart_execute: self.smart_execute,
        }
    }

    /// The exact state `current` should land in: each touched bit set or cleared, every
    /// other bit as it is. Smart execute turns an execute bit on only for a folder or a file
    /// that already has one. The DOS read-only attribute never changes on anything but a
    /// FILE (a folder's is Explorer's customization marker). A link is never changed: its
    /// target is the state it's in.
    pub fn target(&self, current: &AttributeState) -> AttributeState {
        if current.kind == EntryKind::Symlink {
            return *current;
        }
        let mode = current.mode.map(|mode| {
            let mut toggles = self.mode;
            let keeps_execute_off = current.kind != EntryKind::Directory && mode & EXECUTE_BITS == 0;
            if self.smart_execute && keeps_execute_off {
                toggles.on = toggles.on.minus(EXECUTE_BITS);
            }
            toggles.apply(mode)
        });
        let dos = if current.kind == EntryKind::File {
            self.dos
        } else {
            self.dos
                .restricted_to(DosAttributes::ALL.without(DosAttributes::READ_ONLY))
        };
        AttributeState {
            mode,
            flags: self.flags.apply(current.flags),
            dos: dos.apply(current.dos),
            ..*current
        }
    }

    /// Whether the change leaves `current` exactly as it is.
    pub fn is_noop_for(&self, current: &AttributeState) -> bool {
        self.target(current).same_attributes(current)
    }
}

/// Why a write refused, typed: a backend's own refusal, or one of the writer's guards.
#[derive(Debug)]
pub enum AttributeRefusal {
    /// The volume refused (`PermissionDenied` with its errno, `ReadOnly`, `NotFound`,
    /// `NotSupported` for a class this backend can't write, …).
    Volume(VolumeError),
    /// The path holds a link: a write never follows one, and never changes the link itself.
    Link,
    /// The path holds a different node than the one the target was computed from (its
    /// `identity` changed between the read and the write).
    NotTheScannedItem,
}

/// A write that didn't land its target. ❗ A write is several steps (unlock, chmod, relock),
/// so a refusal midway puts back what the earlier steps changed. `resulted` is `None` when
/// the item is exactly as it was before the write, and `Some(state)` when the put-back was
/// refused too, so the caller journals that state like any change.
#[derive(Debug)]
pub struct AttributeWriteError {
    /// Why.
    pub refusal: AttributeRefusal,
    /// What the item wears now, when that isn't what it wore before the write. Boxed: the
    /// rare case shouldn't make every refusal a large `Err` (`clippy::result_large_err`).
    pub resulted: Option<Box<AttributeState>>,
}

impl AttributeWriteError {
    /// A refusal that left the item as it was.
    pub fn untouched(refusal: AttributeRefusal) -> Self {
        Self {
            refusal,
            resulted: None,
        }
    }

    /// The volume's own answer inside the refusal, what a connection lifecycle reads to notice
    /// a server gone (`noting`). `None` for a refusal the backend decided itself (a link, a
    /// swapped item): the server said nothing.
    pub fn volume_error(&self) -> Option<&VolumeError> {
        match &self.refusal {
            AttributeRefusal::Volume(error) => Some(error),
            AttributeRefusal::Link | AttributeRefusal::NotTheScannedItem => None,
        }
    }
}

#[cfg(test)]
#[path = "attributes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "attributes_properties_test.rs"]
mod properties_test;
