//! The routes the engine picks per volume pair (what picks each: `DETAILS.md`
//! § "Routes"), plus the archive forks, each told from a
//! step's slice of the call trace, so a seed can name the routes it reaches
//! and a corpus replay can say which none reached. What a route's detector
//! reads: `DETAILS.md` § "Routes".

use std::borrow::Cow;
use std::collections::BTreeSet;

use cmdr_fs::staging::is_cmdr_scratch_name;

use super::interrupt::Fired;
use super::program::{InterruptKind, Program, Step, StepKind, ZipOn};
use super::run::{InterruptFate, Ran, StepRecord};
use super::scripted_volume::{Call, Side};
use super::world::ZIP;
use crate::transfer::volume::StepAct;

/// One route through the engine a generated step can take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Route {
    /// A file streamed to a scratch name on the destination, then landed.
    StagedWrite,
    /// A file streamed straight to its name (a single-shot or whole-publish
    /// destination, an archive's rewrite on an object store included).
    InPlaceWrite,
    /// A file copied on the server (`copy_on_server`).
    ServerCopy,
    /// An Overwrite landing one forced rename onto the file it replaces.
    OneStepReplace,
    /// An Overwrite setting the original aside, landing, and removing it.
    SwapThroughAside,
    /// A copy or move through the serial driver (fewer than three sources,
    /// or a window of one), which wrote something.
    SerialDriver,
    /// A copy or move of three or more sources through the concurrent
    /// driver (a window past one), which wrote something.
    ConcurrentDriver,
    /// A folder copied onto a folder of its name, merged.
    MergeIntoFolder,
    /// A move within one volume by renaming its sources.
    SameVolumeRename,
    /// A move within one volume by copying, then deleting its sources.
    SameVolumeCopyThenDelete,
    /// A move across volumes whose sources are swept once copied.
    CrossVolumeSweep,
    /// That sweep with several files of a folder under way at once.
    SideBySideSweep,
    /// A delete of the step's picks.
    VolumeDelete,
    /// A dropped session reconnected.
    Reconnect,
    /// A cut-off upload that landed late, taken back by the recheck.
    LateLandingRecheck,
    /// A cancel with rollback taking back what landed.
    RollbackReversal,
    /// A copy into the archive: pulled, rewritten, swapped in, sources kept.
    ArchiveCopyInto,
    /// A move into the archive: swapped in, then the sources removed.
    ArchiveMoveInto,
    /// Entries read out of the archive onto the other end.
    ArchiveExtract,
    /// A move out of the archive: extracted, then the archive rewritten.
    ArchiveMoveOut,
    /// An edit inside the archive, swapped in.
    ArchiveEdit,
}

impl Route {
    /// Every route, so a static test can hold the seeds to all of them.
    pub(crate) const ALL: [Self; 21] = [
        Self::StagedWrite,
        Self::InPlaceWrite,
        Self::ServerCopy,
        Self::OneStepReplace,
        Self::SwapThroughAside,
        Self::SerialDriver,
        Self::ConcurrentDriver,
        Self::MergeIntoFolder,
        Self::SameVolumeRename,
        Self::SameVolumeCopyThenDelete,
        Self::CrossVolumeSweep,
        Self::SideBySideSweep,
        Self::VolumeDelete,
        Self::Reconnect,
        Self::LateLandingRecheck,
        Self::RollbackReversal,
        Self::ArchiveCopyInto,
        Self::ArchiveMoveInto,
        Self::ArchiveExtract,
        Self::ArchiveMoveOut,
        Self::ArchiveEdit,
    ];
}

/// The methods that remove an entry.
const DELETES: [&str; 4] = ["delete", "delete_files", "delete_with_cancel", "delete_directory"];

/// One step as the detectors read it.
struct StepView<'a> {
    step: &'a Step,
    record: &'a StepRecord,
    calls: &'a [Call],
    same_volume: bool,
    /// The side the step reads from (a transfer's source, a delete's side).
    from: Side,
    /// The side it writes to.
    to: Side,
    /// The side holding the archive, when the world has one.
    zip: Option<Side>,
}

/// The last name of `path`.
fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn is_scratch(path: &str) -> bool {
    is_cmdr_scratch_name(leaf(path))
}

impl StepView<'_> {
    fn on(&self, side: Side, method: &str) -> impl Iterator<Item = &Call> {
        self.calls
            .iter()
            .filter(move |call| call.side == side && call.method == method)
    }

    fn path(call: &Call, at: usize) -> Cow<'_, str> {
        call.paths.get(at).map_or(Cow::Borrowed(""), |path| path.wire())
    }

    /// `rename(from → to)` calls on `side`, as text.
    fn renames(&self, side: Side) -> impl Iterator<Item = (Cow<'_, str>, Cow<'_, str>)> {
        self.on(side, "rename")
            .map(|call| (Self::path(call, 0), Self::path(call, 1)))
    }

    /// Whether `side` held a file (or a folder, when `folder`) at `path` before the step.
    fn held_before(&self, side: Side, path: &str, folder: bool) -> bool {
        self.record
            .held_before
            .iter()
            .any(|(at, held, is_dir)| *at == side && held == path && *is_dir == folder)
    }

    /// A removal on `side` at or under one of `roots`.
    fn deletes_under(&self, side: Side, roots: &[String]) -> bool {
        self.calls.iter().any(|call| {
            call.side == side
                && DELETES.contains(&call.method)
                && call.paths.iter().any(|path| {
                    roots
                        .iter()
                        .any(|root| &*path.wire() == root || path.wire().starts_with(&format!("{root}/")))
                })
        })
    }

    /// Whether the source was asked about two files in a row before it was told to delete the first.
    /// One file at a time, each look has its own delete right behind it.
    fn sweeps_side_by_side(&self) -> bool {
        self.calls.iter().enumerate().any(|(at, look)| {
            let rest = &self.calls[at + 1..];
            look.side == self.from
                && look.method == "get_metadata"
                && rest
                    .first()
                    .is_some_and(|next| next.method == "get_metadata" && next.paths != look.paths)
                && rest
                    .iter()
                    .take_while(|call| call.side == self.from)
                    .any(|call| call.method == "delete_files" && call.paths == look.paths)
        })
    }

    fn transfer_sources(&self) -> Vec<String> {
        match &self.record.act {
            Some(StepAct::Transfer(transfer)) => transfer.sources.clone(),
            Some(StepAct::Delete { targets, .. }) => targets.clone(),
            _ => Vec::new(),
        }
    }

    fn fired(&self) -> Option<&Fired> {
        match &self.record.interrupt {
            InterruptFate::Fired(fired) => Some(fired),
            _ => None,
        }
    }

    /// The archive's rewrite landed on its side: its upload swapped in, or
    /// published over it on an object store.
    fn archive_swapped(&self) -> bool {
        self.zip.is_some_and(|side| {
            self.renames(side)
                .any(|(from, to)| to == ZIP && from.starts_with(ZIP) && is_scratch(&from))
                || self.on(side, "publish_whole").any(|call| Self::path(call, 0) == ZIP)
        })
    }

    fn reached(&self, route: Route) -> bool {
        let is_transfer = matches!(self.step.kind, StepKind::Copy | StepKind::Move);
        match route {
            Route::StagedWrite => self
                .on(self.to, "write_from_stream")
                .any(|call| is_scratch(&Self::path(call, 0))),
            Route::InPlaceWrite => {
                self.on(self.to, "write_from_stream")
                    .any(|call| !is_scratch(&Self::path(call, 0)))
                    || self
                        .zip
                        .is_some_and(|side| self.on(side, "publish_whole").next().is_some())
            }
            Route::ServerCopy => self.on(self.to, "copy_on_server").next().is_some(),
            Route::OneStepReplace => {
                let set_aside: Vec<Cow<str>> = self
                    .renames(self.to)
                    .filter(|(from, to)| !is_scratch(from) && is_scratch(to))
                    .map(|(from, _)| from)
                    .collect();
                self.renames(self.to).any(|(from, to)| {
                    is_scratch(&from) && !set_aside.contains(&to) && self.held_before(self.to, &to, false)
                })
            }
            Route::SwapThroughAside => {
                let set_aside: Vec<Cow<str>> = self
                    .renames(self.to)
                    .filter(|(from, to)| !is_scratch(from) && is_scratch(to))
                    .map(|(from, _)| from)
                    .collect();
                self.renames(self.to)
                    .any(|(from, to)| is_scratch(&from) && set_aside.contains(&to))
            }
            Route::SerialDriver | Route::ConcurrentDriver => {
                // Read off the step, not the trace: on one paused thread the
                // concurrent driver's tasks each run to their end in turn, so
                // its calls interleave no differently from the serial one's.
                // The decision is `copy.rs`' `use_concurrent_path`.
                let Some(concurrency) = self.record.concurrency else {
                    return false;
                };
                let concurrent = self.transfer_sources().len() >= 3 && concurrency > 1;
                let wrote = self
                    .calls
                    .iter()
                    .any(|call| call.side == self.to && matches!(call.method, "write_from_stream" | "copy_on_server"));
                wrote && concurrent == (route == Route::ConcurrentDriver)
            }
            Route::MergeIntoFolder => {
                let Some(StepAct::Transfer(transfer)) = &self.record.act else {
                    return false;
                };
                is_transfer
                    && transfer.sources.iter().any(|source| {
                        let base = transfer.dest_folder.trim_end_matches('/');
                        let mapped = format!("{base}/{}", leaf(source));
                        self.held_before(self.from, source, true) && self.held_before(self.to, &mapped, true)
                    })
            }
            Route::SameVolumeRename => {
                let sources = self.transfer_sources();
                self.step.kind == StepKind::Move
                    && self.same_volume
                    && self
                        .renames(self.from)
                        .any(|(from, to)| sources.iter().any(|source| *source == from) && !is_scratch(&to))
            }
            Route::SameVolumeCopyThenDelete => {
                self.step.kind == StepKind::Move
                    && self.same_volume
                    && self.deletes_under(self.from, &self.transfer_sources())
            }
            Route::CrossVolumeSweep => {
                self.step.kind == StepKind::Move
                    && !self.same_volume
                    && self.deletes_under(self.from, &self.transfer_sources())
            }
            Route::SideBySideSweep => self.reached(Route::CrossVolumeSweep) && self.sweeps_side_by_side(),
            Route::VolumeDelete => {
                self.step.kind == StepKind::Delete && self.deletes_under(self.from, &self.transfer_sources())
            }
            Route::Reconnect => self.calls.iter().any(|call| call.method == "attempt_reconnect"),
            Route::LateLandingRecheck => self
                .fired()
                .and_then(|fired| fired.planted.as_ref())
                .is_some_and(|planted| self.deletes_under(self.to, &[planted.wire().into_owned()])),
            Route::RollbackReversal => {
                self.step.interrupt.kind == InterruptKind::CancelWithRollback
                    && self.fired().is_some()
                    && DELETES.iter().any(|method| self.on(self.to, method).next().is_some())
            }
            Route::ArchiveCopyInto => {
                self.step.kind == StepKind::CopyIntoZip
                    && self.archive_swapped()
                    && !DELETES
                        .iter()
                        .any(|method| self.on(self.from, method).any(|call| !is_scratch(&Self::path(call, 0))))
            }
            Route::ArchiveMoveInto => {
                self.step.kind == StepKind::MoveIntoZip
                    && self.archive_swapped()
                    && self.deletes_under(self.from, &self.transfer_sources())
            }
            Route::ArchiveExtract => {
                matches!(self.step.kind, StepKind::CopyOutOfZip | StepKind::MoveOutOfZip)
                    && self.zip.is_some_and(|zip| self.on(zip, "read_range").next().is_some())
                    && (self.on(self.to, "write_from_stream").next().is_some()
                        || self.on(self.to, "copy_on_server").next().is_some())
            }
            Route::ArchiveMoveOut => {
                self.step.kind == StepKind::MoveOutOfZip
                    && self.reached(Route::ArchiveExtract)
                    && self.archive_swapped()
            }
            Route::ArchiveEdit => self.step.kind == StepKind::ZipEdit && self.archive_swapped(),
        }
    }
}

/// Every route each step of `program` reached in `ran`, step by step.
pub(crate) fn reached_by_step(program: &Program, ran: &Ran) -> Vec<BTreeSet<Route>> {
    let same_volume = program.world.pair.is_same_volume();
    let zip = match program.world.zip {
        ZipOn::Neither => None,
        ZipOn::A => Some(Side::A),
        ZipOn::B if same_volume => Some(Side::A),
        ZipOn::B => Some(Side::B),
    };
    let other = |side: Side| match (same_volume, side) {
        (true, _) => Side::A,
        (false, Side::A) => Side::B,
        (false, Side::B) => Side::A,
    };
    program
        .steps
        .iter()
        .zip(&ran.steps)
        .map(|(step, record)| {
            let from = step.side;
            // A step into the archive writes on the archive's side; out of it,
            // on the step's side (`DETAILS.md` § "The input").
            let (from, to) = match step.kind {
                StepKind::CopyIntoZip | StepKind::MoveIntoZip => (from, zip.unwrap_or(from)),
                StepKind::CopyOutOfZip | StepKind::MoveOutOfZip => (zip.unwrap_or(from), from),
                StepKind::Delete
                | StepKind::Touch
                | StepKind::ZipEdit
                | StepKind::ChangeAttributes
                | StepKind::UndoAttributes => (from, from),
                StepKind::Copy | StepKind::Move => (from, other(from)),
            };
            let view = StepView {
                step,
                record,
                calls: ran.calls.get(record.calls.clone()).unwrap_or_default(),
                same_volume,
                from,
                to,
                zip,
            };
            Route::ALL.into_iter().filter(|route| view.reached(*route)).collect()
        })
        .collect()
}

/// Every route any step of `program` reached in `ran`.
pub(crate) fn reached(program: &Program, ran: &Ran) -> BTreeSet<Route> {
    reached_by_step(program, ran).into_iter().flatten().collect()
}

#[cfg(test)]
#[path = "routes_tests.rs"]
mod tests;
