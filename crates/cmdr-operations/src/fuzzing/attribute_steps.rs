//! What a `ChangeAttributes` step asks for, read off the step's fixed byte layout (`DETAILS.md`
//! § "Attribute steps"): b2's folder index picks a mode change, its policy a flags change, b3's
//! answer a DOS change, the zip edit and preview together whether it reaches inside, and
//! apply-to-all flips smart execute. Each table lists the shapes that matter to the walk: a
//! revoke and a grant of the owner's access (the access order), smart execute, the specials,
//! Locked set and cleared (the step order), and a folder's DOS read-only (never written).

use cmdr_fs::metadata::{AttributeChange, BitChange, DosAttributes, UserFlags};

use super::program::{Preview, Step, ZipEditKind};
use crate::attributes::AttributesInside;

/// A mode change: bits on, bits off, smart execute, and how a listing names it.
struct ModeChange(u32, u32, bool, &'static str);

/// Indexed by the step's folder index (`to`, four bits).
const MODES: [ModeChange; 16] = [
    ModeChange(0, 0, false, "mode kept"),
    ModeChange(0, 0o700, false, "u-rwx"),
    ModeChange(0o700, 0, false, "u+rwx"),
    ModeChange(0, 0o020, false, "g-w"),
    ModeChange(0, 0o077, false, "go-rwx"),
    ModeChange(0o555, 0, true, "a+rX"),
    ModeChange(0, 0o100, false, "u-x"),
    ModeChange(0, 0o400, false, "u-r"),
    ModeChange(0o444, 0o7333, false, "a=r"),
    ModeChange(0o6000, 0, false, "ug+s"),
    ModeChange(0o1000, 0, false, "+t"),
    ModeChange(0, 0o777, false, "a-rwx"),
    ModeChange(0o111, 0, false, "a+x"),
    ModeChange(0o220, 0o002, false, "ug+w,o-w"),
    ModeChange(0o700, 0o077, false, "u=rwx,go="),
    ModeChange(0o111, 0, true, "a+X"),
];

/// Indexed by the step's policy (six).
const FLAGS: [(UserFlags, UserFlags, &str); 6] = [
    (UserFlags::NONE, UserFlags::NONE, "flags kept"),
    (UserFlags::LOCKED, UserFlags::NONE, "+Locked"),
    (UserFlags::NONE, UserFlags::LOCKED, "-Locked"),
    (UserFlags::HIDDEN, UserFlags::NONE, "+Hidden"),
    (UserFlags::NONE, UserFlags::HIDDEN, "-Hidden"),
    (UserFlags::LOCKED, UserFlags::HIDDEN, "+Locked -Hidden"),
];

/// Indexed by the step's Stop answer (five).
const DOS: [(DosAttributes, DosAttributes, &str); 5] = [
    (DosAttributes::NONE, DosAttributes::NONE, "DOS kept"),
    (DosAttributes::READ_ONLY, DosAttributes::NONE, "+R"),
    (DosAttributes::NONE, DosAttributes::READ_ONLY, "-R"),
    (
        DosAttributes::HIDDEN.union(DosAttributes::SYSTEM),
        DosAttributes::NONE,
        "+HS",
    ),
    (
        DosAttributes::NONE,
        DosAttributes::ARCHIVE.union(DosAttributes::HIDDEN),
        "-AH",
    ),
];

/// Indexed by the zip edit plus the preview, modulo four.
const INSIDE: [Option<AttributesInside>; 4] = [
    None,
    Some(AttributesInside::Both),
    Some(AttributesInside::Files),
    Some(AttributesInside::Folders),
];

fn indexes(step: &Step) -> (usize, usize, usize, usize) {
    let policy = super::program::policy_index(step.policy);
    let answer = super::program::answer_index(step.answer);
    let edit = [ZipEditKind::Delete, ZipEditKind::Rename, ZipEditKind::Mkdir]
        .iter()
        .position(|edit| *edit == step.zip_edit)
        .unwrap_or(0);
    let preview = [Preview::Miss, Preview::HitWithPerPath, Preview::HitWithoutPerPath]
        .iter()
        .position(|preview| *preview == step.preview)
        .unwrap_or(0);
    (
        usize::from(step.to) % MODES.len(),
        policy,
        answer,
        (edit + preview) % INSIDE.len(),
    )
}

/// The change a `ChangeAttributes` step asks for, and whether it reaches inside.
pub(crate) fn change_of(step: &Step) -> (AttributeChange, Option<AttributesInside>) {
    let (mode, flags, dos, inside) = indexes(step);
    let ModeChange(on, off, smart, _) = MODES[mode];
    let (flags_on, flags_off, _) = FLAGS[flags];
    let (dos_on, dos_off, _) = DOS[dos];
    let change = AttributeChange::NONE
        .with_mode(on, BitChange::On)
        .with_mode(off, BitChange::Off)
        .with_flags(flags_on, BitChange::On)
        .with_flags(flags_off, BitChange::Off)
        .with_dos(dos_on, BitChange::On)
        .with_dos(dos_off, BitChange::Off)
        .with_smart_execute(smart != step.apply_to_all);
    (change, INSIDE[inside])
}

/// How a listing names the change.
pub(crate) fn describe(step: &Step) -> String {
    let (mode, flags, dos, inside) = indexes(step);
    let smart = MODES[mode].2 != step.apply_to_all;
    format!(
        "{} {} {}{}, inside {:?}",
        MODES[mode].3,
        FLAGS[flags].2,
        DOS[dos].2,
        if smart { ", smart X" } else { "" },
        INSIDE[inside]
    )
}

/// The step fields that pick a change: the inverse of [`change_of`]'s reading, for a seed.
pub(crate) struct Pick {
    /// Index into the mode changes (0–15).
    pub(crate) mode: u8,
    /// Index into the flags changes (0–5).
    pub(crate) flags: usize,
    /// Index into the DOS changes (0–4).
    pub(crate) dos: usize,
    /// Index into the inside choices: none, both, files, folders.
    pub(crate) inside: usize,
}

impl Pick {
    /// Writes this pick into `step`'s fields.
    pub(crate) fn into_step(self, mut step: Step) -> Step {
        step.to = self.mode;
        step.policy = super::program::policy_at(self.flags);
        step.answer = super::program::answer_at(self.dos);
        // Folders (3) is the last edit plus a preview step.
        step.zip_edit = [ZipEditKind::Delete, ZipEditKind::Rename, ZipEditKind::Mkdir][self.inside.min(2)];
        step.preview = if self.inside >= 3 {
            Preview::HitWithPerPath
        } else {
            Preview::Miss
        };
        step
    }
}

#[cfg(test)]
#[path = "attribute_steps_tests.rs"]
mod tests;
