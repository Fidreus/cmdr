//! The checks a plan passes before the confirmation lets it run. Pure and
//! wasm-clean: the host reads each side's facts off its volume ([`SideFacts`]) and
//! hands them in with the plan.
//!
//! A [`GuardRefusal`] stops the run; the user changes the plan or the options. A
//! [`SyncWarning`] lets it run, and the confirmation shows it as its own group
//! ("Older overwrites newer" first, permanent deletes with their explanation).
//! Both are typed so the frontend words them; nothing here produces prose.
//!
//! These are the PLAN's checks. The run re-checks every item just before it acts
//! (`ExpectedTargets` in `cmdr-operations`), so a file that changed between the
//! comparison and the run is skipped, not overwritten.
//!
//! The entry point is [`check`].
//!
//! What each refusal and warning counts, and over what: `DETAILS.md` § "Guards".

use serde::{Deserialize, Serialize};

use crate::model::{ChildState, NodeKind, PlanAction, SyncMode, SyncPairs, SyncSide, SyncTree, Verdict};

/// The share of a target's entries a run may delete before it's refused, in
/// percent: [`GuardLimits::max_removal_percent`]'s default.
pub const DEFAULT_MAX_REMOVAL_PERCENT: u8 = 50;

/// The limits a plan is held to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardLimits {
    /// The most a run may delete on one side, as a percentage of that side's
    /// entries. 100 turns the check off.
    pub max_removal_percent: u8,
}

impl Default for GuardLimits {
    fn default() -> Self {
        Self {
            max_removal_percent: DEFAULT_MAX_REMOVAL_PERCENT,
        }
    }
}

/// A route that serves a root instead of the drive under it. A sync refuses to
/// write into any of them; the host maps `cmdr_fs`'s `RoutedKind` here (an
/// archive inside a snapshot is an `Archive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SyncRoute {
    /// Inside a `.zip` or other archive.
    Archive,
    /// Inside a repo's virtual `.git` trees.
    Git,
    /// Inside a restic repo's snapshots.
    Restic,
}

/// What the host knows about one side's volume and root, read before the guards
/// run. Not a wire type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SideFacts {
    /// The volume takes no writes.
    pub read_only: bool,
    /// Deletes there go to a trash; otherwise they're permanent.
    pub has_trash: bool,
    /// The volume reports upload times, not modification times (S3), so dates
    /// say nothing about which copy is newer.
    pub dates_are_upload_times: bool,
    /// The route serving the root, if one does.
    pub route: Option<SyncRoute>,
    /// This side's root is the other side's, or a folder above or below it, on
    /// the same storage: a run would act on its own work (a mirror deletes what it
    /// just copied, a copy lands inside its own source).
    pub overlaps_other_root: bool,
}

/// Why a plan can't run. Typed, so the frontend words it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GuardRefusal {
    /// The run would delete more of one side than the limit allows.
    TooManyRemovals {
        /// The side losing entries.
        side: SyncSide,
        /// How many entries the run deletes there.
        removing: u64,
        /// How many entries that side holds.
        total: u64,
        /// The limit it passed, in percent.
        limit_percent: u8,
    },
    /// A mirror from an empty root would delete everything on the other side,
    /// the classic unplugged-drive accident.
    EmptySideWouldMirror {
        /// The empty side.
        side: SyncSide,
    },
    /// The run writes to a side that takes no writes.
    ReadOnlyTarget {
        /// The side it would write to.
        side: SyncSide,
    },
    /// One root is the other, or holds it, on the same storage. Refused whatever
    /// the plan: the two sides aren't two trees.
    RootsOverlap,
    /// The plan holds actions its mode never takes (a delete outside a mirror, a
    /// write to the left in an update or a mirror, a replacement where the mode
    /// never deletes). `set_action` never makes one; this is the plan's last check.
    ActionOutsideMode {
        /// How many rows carry one.
        count: u64,
    },
    /// The run writes into an archive or a snapshot.
    RootInsideRoute {
        /// The side it would write to.
        side: SyncSide,
        /// What serves that root.
        route: SyncRoute,
    },
}

/// Something the confirmation shows before a run, which doesn't stop it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SyncWarning {
    /// That side's dates are upload times (S3): date comparisons there mean
    /// little, and Size only is the safer choice.
    S3DatesAreUploadTimes {
        /// The side whose dates are upload times.
        side: SyncSide,
    },
    /// Copies that replace a NEWER target with an older source (a user's override,
    /// or a mirror). Shown first.
    OlderOverwritesNewer {
        /// How many copies do.
        count: u64,
    },
    /// Deletes on a side with no trash, which can't be taken back.
    PermanentDeletes {
        /// The side without a trash.
        side: SyncSide,
        /// How many entries go.
        count: u64,
    },
    /// Folders the walk couldn't read: their pairs are unknown, and the run
    /// leaves them alone.
    UnreadableFolders {
        /// How many folders, both sides together.
        count: u64,
    },
}

/// What the guards found: the plan runs only with no refusals.
// DEFAULT-OK: no refusals and no warnings is what an empty plan earns.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GuardOutcome {
    /// What stops the run.
    pub refusals: Vec<GuardRefusal>,
    /// What the confirmation shows alongside.
    pub warnings: Vec<SyncWarning>,
}

/// Checks a plan before the confirmation lets it run. Refusals, in this order:
/// roots that overlap; actions the mode never takes; an empty or unreadable
/// mirror source against a target with entries; a written
/// side that's read-only or inside a route; a side losing more than the limit
/// (deletes, plus copies that replace an entry of another kind, against that
/// side's entries). Warnings, in the confirmation's order: older copies over newer
/// ones, permanent deletes per side, unreadable folders, and S3's upload-time
/// dates (only when a pair was told apart by date).
pub fn check(
    pairs: &SyncPairs,
    left: &SyncTree,
    right: &SyncTree,
    mode: SyncMode,
    left_facts: SideFacts,
    right_facts: SideFacts,
    limits: GuardLimits,
) -> GuardOutcome {
    let tally = Tally::of(pairs);
    let mut outcome = GuardOutcome::default();

    if left_facts.overlaps_other_root || right_facts.overlaps_other_root {
        outcome.refusals.push(GuardRefusal::RootsOverlap);
    }
    let outside = pairs
        .iter()
        .filter(|(_, row)| crate::plan::allowed(mode, row, row.action).is_err())
        .count() as u64;
    if outside > 0 {
        outcome
            .refusals
            .push(GuardRefusal::ActionOutsideMode { count: outside });
    }

    if mode == SyncMode::MirrorRight && has_entries(right) && !has_readable_entries(left) {
        outcome
            .refusals
            .push(GuardRefusal::EmptySideWouldMirror { side: SyncSide::Left });
    }
    for (side, facts, tree) in [
        (SyncSide::Left, left_facts, left),
        (SyncSide::Right, right_facts, right),
    ] {
        let at = side_index(side);
        if !tally.writes[at] {
            continue;
        }
        if facts.read_only {
            outcome.refusals.push(GuardRefusal::ReadOnlyTarget { side });
        }
        if let Some(route) = facts.route {
            outcome.refusals.push(GuardRefusal::RootInsideRoute { side, route });
        }
        let total = (tree.node_count() as u64).saturating_sub(1);
        let removing = tally.removals[at];
        if limits.max_removal_percent < 100
            && removing > 0
            && u128::from(removing) * 100 > u128::from(total) * u128::from(limits.max_removal_percent)
        {
            outcome.refusals.push(GuardRefusal::TooManyRemovals {
                side,
                removing,
                total,
                limit_percent: limits.max_removal_percent,
            });
        }
    }

    if tally.older_overwrites_newer > 0 {
        outcome.warnings.push(SyncWarning::OlderOverwritesNewer {
            count: tally.older_overwrites_newer,
        });
    }
    for (side, facts) in [(SyncSide::Left, left_facts), (SyncSide::Right, right_facts)] {
        let count = tally.removals[side_index(side)];
        if count > 0 && !facts.has_trash {
            outcome.warnings.push(SyncWarning::PermanentDeletes { side, count });
        }
    }
    let unreadable = unreadable_folders(left) + unreadable_folders(right);
    if unreadable > 0 {
        outcome
            .warnings
            .push(SyncWarning::UnreadableFolders { count: unreadable });
    }
    if tally.dated {
        for (side, facts) in [(SyncSide::Left, left_facts), (SyncSide::Right, right_facts)] {
            if facts.dates_are_upload_times {
                outcome.warnings.push(SyncWarning::S3DatesAreUploadTimes { side });
            }
        }
    }
    outcome
}

/// What the plan does to each side, counted once over the rows.
struct Tally {
    /// Whether the plan writes each side (`[left, right]`).
    writes: [bool; 2],
    /// Entries each side loses: deletes, plus copies that replace another kind.
    removals: [u64; 2],
    older_overwrites_newer: u64,
    /// A pair was told apart by date, so the dates mattered.
    dated: bool,
}

impl Tally {
    fn of(pairs: &SyncPairs) -> Self {
        let mut tally = Self {
            writes: [false; 2],
            removals: [0; 2],
            older_overwrites_newer: 0,
            dated: false,
        };
        for (_, row) in pairs.iter() {
            // Told apart by date: a newer side, or a differing pair whose times
            // picked update's default (`plan::default_action`).
            tally.dated |= matches!(row.verdict, Verdict::LeftNewer | Verdict::RightNewer)
                || (row.verdict == Verdict::Differs && row.time_order.is_some_and(|order| order.is_ne()));
            let (side, removes) = match row.action {
                PlanAction::CopyToRight => {
                    tally.older_overwrites_newer += u64::from(row.target_is_newer(SyncSide::Right));
                    (SyncSide::Right, row.verdict == Verdict::TypeConflict)
                }
                PlanAction::CopyToLeft => {
                    tally.older_overwrites_newer += u64::from(row.target_is_newer(SyncSide::Left));
                    (SyncSide::Left, row.verdict == Verdict::TypeConflict)
                }
                PlanAction::DeleteLeft => (SyncSide::Left, true),
                PlanAction::DeleteRight => (SyncSide::Right, true),
                PlanAction::Nothing | PlanAction::Skip | PlanAction::Undecided => continue,
            };
            let at = side_index(side);
            tally.writes[at] = true;
            tally.removals[at] += u64::from(removes);
        }
        tally
    }
}

fn side_index(side: SyncSide) -> usize {
    match side {
        SyncSide::Left => 0,
        SyncSide::Right => 1,
    }
}

fn has_entries(tree: &SyncTree) -> bool {
    tree.node_count() > 1
}

/// The root was read and holds something. An unreadable root counts as empty
/// here: a mirror from it is the unplugged-drive accident too.
fn has_readable_entries(tree: &SyncTree) -> bool {
    tree.child_state(tree.root()) == ChildState::Read && has_entries(tree)
}

fn unreadable_folders(tree: &SyncTree) -> u64 {
    let mut count = 0;
    let mut stack = vec![tree.root()];
    while let Some(dir) = stack.pop() {
        if tree.child_state(dir) == ChildState::Unreadable {
            count += 1;
        }
        stack.extend(tree.children(dir).filter(|&id| tree.node(id).kind == NodeKind::Dir));
    }
    count
}
