//! What an archive edit left behind or has to say beside its outcome ([`EditLeftovers`]), and
//! the hand-off of the upload temps it couldn't delete.

use std::sync::Arc;

use super::super::in_flight_temps::{self, VolumeHome};
use super::super::state::WriteOperationState;
use super::super::transfer::leftover_cleanup::{LeftBehind, finish_in_background};
use super::super::transfer::recovered_name::{KeptNewData, take_kept_originals, with_originals_kept};
use super::super::types::{
    AppearedDuringMove, AskedAboutArchive, CancelRollback, LeftOutOfArchive, OriginalsStillInPlace, OutOfReach,
    RecoveredOriginal, StagedLeftoverFate, StagedLeftovers, TopLevelSkipped, WriteOperationError,
};
use super::left_out::LeftOut;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::{ConnectionState, Volume, VolumeId};

/// What an archive edit left behind, which its terminal event names beside its outcome.
pub(crate) struct EditLeftovers {
    /// What a move INTO an archive left in its source (`copy_into.rs`), `None` otherwise.
    pub(super) appeared_during_move: Option<AppearedDuringMove>,
    /// The originals a move INTO an archive hadn't removed when it was
    /// cancelled, the archive written by then. `write-cancelled` counts them, which
    /// is what tells the person the archive isn't as it was.
    pub(super) still_in_place: Option<OriginalsStillInPlace>,
    /// Complete archives a remote edit's swap, or a compress's publish, kept
    /// when it stopped after the way was cleared: left recorded for the drive's
    /// next arrival, or saved under a ` (recovered)` name (`KeptNewData`).
    /// `write-cancelled` names them, as a copy's does, and so does a failure,
    /// beside its cause (`WriteOperationError::NewFilesKept`).
    pub(super) kept: KeptNewData,
    /// Originals a swap (or a publish) left at their asides for the drive's
    /// next arrival (`recovered_name::take_kept_originals`): the archive's
    /// name may be empty until then, so `write-cancelled` names each in its
    /// `recovered`, and a failure wraps its cause in
    /// `WriteOperationError::OriginalsKeptAside`.
    pub(super) originals: Vec<RecoveredOriginal>,
    /// Upload temps the edit couldn't delete as it stopped, by fate: handed to
    /// the background cleanup ([`hand_off_temps`]), and named on
    /// `write-cancelled` as a copy's are.
    pub(super) scratch: Vec<StagedLeftovers>,
    /// The drive's name, for the line that says where they are.
    pub(super) volume_name: String,
    /// What a compress left out of its new archive; `None` for every other edit.
    pub(super) left_out: Option<LeftOutOfArchive>,
    /// Which of the items the person picked those are; `None` for every other edit.
    pub(super) top_level_skipped: Option<TopLevelSkipped>,
    /// What it couldn't take along because no path reaches it (`crate::out_of_reach`).
    pub(super) out_of_reach: Option<OutOfReach>,
    /// How a compress that asked about its archive went on; `None` for every other edit.
    pub(super) asked_about_archive: Option<AskedAboutArchive>,
    /// What the archive its sources came from holds that no listing shows (`Volume::unlisted_files`).
    pub(super) unlisted_in_source: usize,
    /// Whether its sources came out of a disk image nobody checked (`Volume::copies_go_unchecked`).
    pub(super) source_unchecked: bool,
}

impl EditLeftovers {
    /// Adds what a compress left out.
    pub(super) fn leaving_out(mut self, left_out: &LeftOut) -> Self {
        self.left_out = left_out.for_event();
        self.top_level_skipped = Some(left_out.tops);
        self
    }

    /// Adds how a compress that asked about its archive went on.
    pub(super) fn having_asked(mut self, asked: Option<AskedAboutArchive>) -> Self {
        self.asked_about_archive = asked;
        self
    }

    /// What a `write-cancelled` names: the temps it couldn't delete and the
    /// new archives it kept.
    pub(super) fn on_cancel(self) -> CancelRollback {
        let mut rollback = CancelRollback::none();
        if let Some(originals) = self.still_in_place {
            rollback = rollback.with_originals_still_in_place(originals);
        }
        rollback
            .with_staged_leftovers(
                self.scratch
                    .into_iter()
                    .chain(self.kept.groups(&self.volume_name))
                    .collect(),
            )
            .with_recovered(self.originals)
    }

    /// These, with the originals a cancelled move into an archive left in place.
    pub(super) fn with_originals(mut self, still_in_place: Option<OriginalsStillInPlace>) -> Self {
        self.still_in_place = still_in_place;
        self
    }

    /// `failure`, naming around it the originals it left at their asides
    /// (`WriteOperationError::OriginalsKeptAside`) and beside it the new
    /// archives the stop kept (`WriteOperationError::NewFilesKept`), all but
    /// one it names itself.
    /// Scratch it couldn't delete is the background cleanup's, as a copy's is.
    pub(crate) fn beside(self, failure: WriteOperationError) -> WriteOperationError {
        let kept: Vec<StagedLeftovers> = self.kept.beside(&failure).groups(&self.volume_name).collect();
        with_originals_kept(failure, self.originals).with_new_files_kept(&kept)
    }

    /// Takes the new archives `state`'s stop kept, on the drive
    /// `parent_volume_id` names, beside what a move into an archive left in
    /// its source, and hands the temps it couldn't delete to the background
    /// cleanup on that drive ([`hand_off_temps`]).
    pub(crate) fn of(
        state: &Arc<WriteOperationState>,
        parent_volume_id: &VolumeId,
        appeared_during_move: Option<AppearedDuringMove>,
    ) -> Self {
        let kept = KeptNewData::take(state);
        let originals = take_kept_originals(state);
        let volume = state.volume(parent_volume_id);
        let volume_name = volume
            .as_ref()
            .map_or_else(|| parent_volume_id.to_string(), |volume| volume.name().to_owned());
        let scratch = hand_off_temps(state, parent_volume_id, volume.as_ref(), volume_name.as_str());
        Self {
            appeared_during_move,
            still_in_place: None,
            kept,
            originals,
            scratch,
            volume_name: volume_name.to_string(),
            left_out: None,
            top_level_skipped: None,
            asked_about_archive: None,
            out_of_reach: None,
            unlisted_in_source: 0,
            source_unchecked: false,
        }
    }

    /// Carries what an archive the sources came from holds that no listing shows.
    pub(super) fn with_unlisted_in_source(mut self, count: usize) -> Self {
        self.unlisted_in_source = count;
        self
    }

    /// Carries whether its sources came out of a disk image nobody checked.
    pub(super) fn from_unchecked_source(mut self, unchecked: bool) -> Self {
        self.source_unchecked = unchecked;
        self
    }

    /// Carries what the edit couldn't take along. `moved_folders`: the folders a move into the
    /// archive was asked for, as text (`WriteOperationState::out_of_reach`).
    pub(super) fn without_reaching(
        self,
        state: &WriteOperationState,
        moved_folders: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            out_of_reach: state.out_of_reach(moved_folders),
            ..self
        }
    }
}

/// Hands the upload temps an edit couldn't delete to the background cleanup on
/// the parent's drive (`transfer/leftover_cleanup.rs`), as a copy's stop does,
/// and answers the cancel summary's lines for them. A remote zip edit's or a
/// compress's `StagedWrite::abandon` leaves a temp listed when the share can't
/// take the delete, and both name-and-age reaps skip a recorded temp, so
/// nothing else reaches it before the next launch (#574).
///
/// Their records live in the parent's path space: a remote edit's state names
/// no destination (`StagedWrite::begin_over_original` records under the
/// parent), and a compress's destination is the parent. Skipped once tier 2
/// fired, as a copy's cleanup is: the records stay for the startup sweep.
fn hand_off_temps(
    state: &Arc<WriteOperationState>,
    parent_volume_id: &VolumeId,
    volume: Option<&Arc<dyn Volume>>,
    volume_name: &str,
) -> Vec<StagedLeftovers> {
    if state.backend_abort.is_cancelled() {
        return Vec::new();
    }
    let temps = std::mem::take(&mut *state.in_flight_volume_temps.lock_ignore_poison());
    if temps.is_empty() {
        return Vec::new();
    }
    let home = VolumeHome::new(parent_volume_id);
    let Some(volume) = volume else {
        // The drive left: its next arrival's sweep removes them.
        for temp in &temps {
            in_flight_temps::keep_temp_for_arrival(state, Some(home.clone()), temp);
        }
        return StagedLeftovers::of(StagedLeftoverFate::RemovedWhenBack, &temps, volume_name)
            .into_iter()
            .collect();
    };
    let left = if volume.connection_state().is_none_or(ConnectionState::is_live) {
        LeftBehind {
            refused: temps,
            ..LeftBehind::default()
        }
    } else {
        LeftBehind {
            out: temps,
            ..LeftBehind::default()
        }
    };
    let scratch = [
        (StagedLeftoverFate::Refused, &left.refused),
        (StagedLeftoverFate::RemovedWhenBack, &left.out),
    ]
    .into_iter()
    .filter_map(|(fate, paths)| StagedLeftovers::of(fate, paths, volume_name))
    .collect();
    finish_in_background(volume, state, Some(home), left);
    scratch
}
