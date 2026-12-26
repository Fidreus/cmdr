//! What the Change attributes dialog shows before anything changes: the selected items'
//! attributes and models, folded into one answer. Top-level items only, never what's inside
//! a folder (that part's state shows nowhere until the operation runs), and links are
//! counted, never read through: the operation never changes them.
//!
//! The dialog gets this summary, ❌ never a state per item: a ⌘A over 200,000 rows stays a
//! handful of numbers on the wire.

use cmdr_fs::volume::VolumeId;
use std::sync::Arc;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::metadata::{
    AttributeModel, AttributeModelAnswer, AttributeState, AttributesUnavailable, DosAttributes, UserFlags,
};
use cmdr_fs::volume::{EntryKind, Volume};
use futures_util::{StreamExt, stream};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::routed_writes::first_routed;
use crate::types::HomeFolderRelation;

/// How many items the summary reads at once, capped by the volume's own limit.
const READS_AT_ONCE: usize = 16;

/// One attribute over the selection: every item wears it, none does, or some do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum BitSummary {
    /// Every item counted wears it.
    On,
    /// No item counted wears it (also when no item was counted).
    Off,
    /// Some do, some don't.
    Mixed,
}

/// The selected items' attributes, folded for the Change attributes dialog
/// ([`crate::Operations::attributes_summary`]). Counts and bit states cover the items a
/// change can reach: not the links, not an item that couldn't be read, not an item on a
/// filesystem where nothing can change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AttributesSummary {
    /// Why nothing in the selection can change, when nothing can: the first item's reason.
    /// `None` while anything can (or when every item is a link, which `links` says).
    pub unavailable: Option<AttributesUnavailable>,
    /// Files a change reaches.
    pub files: usize,
    /// Folders a change reaches.
    pub folders: usize,
    /// Links: counted, never changed, never followed.
    pub links: usize,
    /// Items that couldn't be read (gone since the listing, or no access): left out.
    pub unreadable: usize,
    /// Items on a filesystem where nothing can change, while others can: left as they are.
    pub left_out: usize,
    /// Why the first of `left_out` can't change.
    pub left_out_reason: Option<AttributesUnavailable>,
    /// Whether the mode can change on every item counted.
    pub can_change_mode: bool,
    /// Whether macOS's Locked can change on every item counted.
    pub can_change_locked: bool,
    /// Whether macOS's Hidden flag can change on every item counted.
    pub can_change_hidden: bool,
    /// Whether the four DOS attributes can change on every item counted.
    pub can_change_dos: bool,
    /// The mode bits (`0o7777`) every item with a mode wears.
    pub mode_on: u32,
    /// The mode bits some items wear and some don't.
    pub mode_mixed: u32,
    /// macOS's Locked (`uchg`).
    pub locked: BitSummary,
    /// macOS's Hidden flag (`UF_HIDDEN`), never the leading dot.
    pub hidden: BitSummary,
    /// The DOS read-only attribute, over FILES only (a folder's is Explorer's customization
    /// marker and never changes). `None` when no file was counted.
    pub dos_read_only: Option<BitSummary>,
    /// The DOS hidden attribute.
    pub dos_hidden: BitSummary,
    /// The DOS system attribute.
    pub dos_system: BitSummary,
    /// The DOS archive attribute.
    pub dos_archive: BitSummary,
    /// Some item has an access list (macOS ACL), which a change leaves as it is.
    pub any_has_acl: bool,
    /// Some item wears a system lock (`schg`, `sappnd`) only an administrator clears.
    pub any_system_locked: bool,
    /// A selected item is the person's home folder, or a folder holding it (`/`, `/Users`):
    /// the dialog's caution before a change reaches everything inside.
    pub home_folder: Option<HomeFolderRelation>,
}

/// One selected item as the summary read it.
enum Read {
    Link,
    Unreadable,
    LeftOut(AttributesUnavailable),
    Counted(AttributeState, AttributeModel),
}

/// "Every item wears it" and "some item wears it", over a typed bit set.
#[derive(Clone, Copy)]
struct Seen<T> {
    all: T,
    any: T,
}

/// The running fold. Pure, so its cells need no volume.
// DEFAULT-OK: the empty fold has counted nothing, and every field says exactly that: no item,
// no model yet, no bits seen.
#[derive(Default)]
struct Fold {
    files: usize,
    folders: usize,
    links: usize,
    unreadable: usize,
    left_out: usize,
    left_out_reason: Option<AttributesUnavailable>,
    model: Option<AttributeModel>,
    mode: Option<Seen<u32>>,
    flags: Option<Seen<UserFlags>>,
    dos: Option<Seen<DosAttributes>>,
    file_dos: Option<Seen<DosAttributes>>,
    any_has_acl: bool,
    any_system_locked: bool,
}

impl Fold {
    fn add(&mut self, read: Read) {
        match read {
            Read::Link => self.links += 1,
            Read::Unreadable => self.unreadable += 1,
            Read::LeftOut(reason) => {
                self.left_out += 1;
                self.left_out_reason.get_or_insert(reason);
            }
            Read::Counted(state, model) => self.count(&state, model),
        }
    }

    fn count(&mut self, state: &AttributeState, model: AttributeModel) {
        if state.kind == EntryKind::Directory {
            self.folders += 1;
        } else {
            self.files += 1;
            self.file_dos = Some(seen_dos(self.file_dos, state.dos));
        }
        self.model = Some(self.model.map_or(model, |so_far| AttributeModel {
            mode: so_far.mode && model.mode,
            flags: so_far.flags.intersection(model.flags),
            dos: so_far.dos.intersection(model.dos),
        }));
        if let Some(mode) = state.mode {
            self.mode = Some(self.mode.map_or(Seen { all: mode, any: mode }, |seen| Seen {
                all: seen.all & mode,
                any: seen.any | mode,
            }));
        }
        self.flags = Some(self.flags.map_or(
            Seen {
                all: state.flags,
                any: state.flags,
            },
            |seen| Seen {
                all: seen.all.intersection(state.flags),
                any: seen.any.union(state.flags),
            },
        ));
        self.dos = Some(seen_dos(self.dos, state.dos));
        self.any_has_acl |= state.has_acl;
        self.any_system_locked |= state.system_locked;
    }

    fn finish(self, home_folder: Option<HomeFolderRelation>) -> AttributesSummary {
        let model = self.model.unwrap_or(AttributeModel::NONE);
        let mode = self.mode.unwrap_or(Seen { all: 0, any: 0 });
        let flag = |flag: UserFlags| self.flags.map_or(BitSummary::Off, |seen| bit(seen, flag));
        let dos = |attribute: DosAttributes| self.dos.map_or(BitSummary::Off, |seen| bit(seen, attribute));
        let counted = self.files + self.folders;
        AttributesSummary {
            // Nothing counted but something left out: the whole selection is unavailable.
            unavailable: if counted == 0 { self.left_out_reason } else { None },
            files: self.files,
            folders: self.folders,
            links: self.links,
            unreadable: self.unreadable,
            left_out: if counted == 0 { 0 } else { self.left_out },
            left_out_reason: if counted == 0 { None } else { self.left_out_reason },
            can_change_mode: model.mode && self.mode.is_some(),
            can_change_locked: model.flags.contains(UserFlags::LOCKED),
            can_change_hidden: model.flags.contains(UserFlags::HIDDEN),
            can_change_dos: model.dos.contains(DosAttributes::ALL),
            mode_on: mode.all,
            mode_mixed: mode.any & !mode.all,
            locked: flag(UserFlags::LOCKED),
            hidden: flag(UserFlags::HIDDEN),
            dos_read_only: self.file_dos.map(|seen| bit(seen, DosAttributes::READ_ONLY)),
            dos_hidden: dos(DosAttributes::HIDDEN),
            dos_system: dos(DosAttributes::SYSTEM),
            dos_archive: dos(DosAttributes::ARCHIVE),
            any_has_acl: self.any_has_acl,
            any_system_locked: self.any_system_locked,
            home_folder,
        }
    }
}

fn seen_dos(seen: Option<Seen<DosAttributes>>, dos: DosAttributes) -> Seen<DosAttributes> {
    seen.map_or(Seen { all: dos, any: dos }, |seen| Seen {
        all: seen.all.intersection(dos),
        any: seen.any | dos,
    })
}

/// A typed bit set's "contains", for [`bit`].
trait HasBit: Copy {
    fn has(self, bit: Self) -> bool;
}

impl HasBit for UserFlags {
    fn has(self, bit: Self) -> bool {
        self.contains(bit)
    }
}

impl HasBit for DosAttributes {
    fn has(self, bit: Self) -> bool {
        self.contains(bit)
    }
}

fn bit<T: HasBit>(seen: Seen<T>, which: T) -> BitSummary {
    if seen.all.has(which) {
        BitSummary::On
    } else if seen.any.has(which) {
        BitSummary::Mixed
    } else {
        BitSummary::Off
    }
}

impl crate::Operations {
    /// The Change attributes dialog's summary of `items` (top-level paths on `volume_id`):
    /// each read without following a link, with what its filesystem lets a change touch.
    /// Reads run several at once; a `cancel` (the dialog closed) stops the rest and answers
    /// `None`, as does a volume that isn't registered (it left).
    ///
    /// On the local disk the home-folder check costs a `stat` per distinct parent folder, as
    /// every start's guard does (`home_folder.rs`).
    pub async fn attributes_summary(
        &self,
        volume_id: &VolumeId,
        items: Vec<AppPathBuf>,
        cancel: &CancellationToken,
    ) -> Option<AttributesSummary> {
        let volume = self.host().volumes().get(volume_id)?;
        let home_folder = self.home_folder_hit(volume_id, &items).map(|hit| hit.relation);
        let mut fold = Fold::default();
        // A path a route serves (a zip, a repo's `.git`, a restic snapshot) and a backend
        // with no attributes at all answer without a read per item.
        let nothing_here =
            !volume.supports_attribute_changes() || first_routed(self.host(), volume_id, &items).await.is_some();
        if nothing_here {
            for _ in &items {
                fold.add(Read::LeftOut(AttributesUnavailable::NotSupportedHere));
            }
            return Some(fold.finish(home_folder));
        }
        let at_once = READS_AT_ONCE.min(volume.max_concurrent_ops().max(1));
        let mut reads = stream::iter(items)
            .map(|path| read_one(Arc::clone(&volume), path, cancel.clone()))
            .buffer_unordered(at_once);
        while let Some(read) = reads.next().await {
            if cancel.is_cancelled() {
                return None;
            }
            fold.add(read);
        }
        Some(fold.finish(home_folder))
    }
}

async fn read_one(volume: Arc<dyn Volume>, path: AppPathBuf, cancel: CancellationToken) -> Read {
    if cancel.is_cancelled() {
        return Read::Unreadable;
    }
    let Ok(state) = volume.read_attributes(&path).await else {
        return Read::Unreadable;
    };
    if state.kind == EntryKind::Symlink {
        return Read::Link;
    }
    match volume.attribute_model_at(&path).await {
        AttributeModelAnswer::Available(model) => Read::Counted(state, model),
        AttributeModelAnswer::Unavailable(reason) => Read::LeftOut(reason),
    }
}

#[cfg(test)]
#[path = "summary_tests.rs"]
mod tests;
