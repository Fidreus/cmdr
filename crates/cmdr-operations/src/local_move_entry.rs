//! The local move engine's own entry, for the engine's cells.
//!
//! ❗ Test-only. No door starts a move here: the window, the approval bridge, and an agent's
//! tool all go through [`Operations::start_volume_move`] (`routing.rs`), which runs the same
//! local engine for every local move (`transfer/volume/move.rs`). The cells that pin the local
//! engine's start (the home-folder guard, leaves, source binding, lanes and sides) drive this
//! entry because it takes its `volume_ids`, `lanes`, and `sides` as arguments.

use cmdr_fs::volume::{VolumeId, root_volume_id_ref};
use std::sync::Arc;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::LaneKey;
use cmdr_operation_log::types::Initiator;

use super::leaf_validation::validate_transfer_leaves;
use super::source_binding::ExpectedSources;
use super::types::{
    HomeFolderAction, VolumeCopyConfig, WriteOperationConfig, WriteOperationError, WriteOperationStartResult,
};
use super::wire_paths::{distinct_sources, start_key, start_native, start_natives};
use super::{OperationEventSink, Operations, transfer_sides};

impl Operations {
    /// The local engine's own entry for a same-`root` move: the home-folder guard, leaves
    /// validated before anything is admitted (`leaf_validation::validate_transfer_leaves`),
    /// then the local move.
    ///
    /// ❗ Test-only. No door starts a move here: every caller (the window, the approval
    /// bridge, an agent's tool) goes through [`Self::start_volume_move`], which runs the same
    /// local engine for every local move (`transfer/volume/move.rs`). The engine's cells
    /// drive this entry directly for its `volume_ids`, `lanes`, and `sides` arguments.
    ///
    /// `expected_sources` is the caller's source binding, or `None` for the ordinary
    /// user-started case. `source_binding.rs`.
    #[allow(
        clippy::too_many_arguments,
        reason = "the manager's context alongside the op's own inputs"
    )]
    pub(crate) async fn move_files_start(
        &self,
        events: Arc<dyn OperationEventSink>,
        sources: Vec<AppPathBuf>,
        destination: AppPathBuf,
        config: WriteOperationConfig,
        volume_ids: Vec<VolumeId>,
        lanes: Option<Vec<LaneKey>>,
        initiator: Initiator,
        expected_sources: Option<ExpectedSources>,
        sides: Option<transfer_sides::TransferSides>,
    ) -> Result<WriteOperationStartResult, WriteOperationError> {
        #[cfg(not(target_family = "wasm"))]
        let mut clock = crate::StartClock::new("move start");
        // A path the list names twice is one item (`wire_paths::distinct_sources`).
        let sources = distinct_sources(sources);
        let root = root_volume_id_ref();
        #[cfg(not(target_family = "wasm"))]
        if self.host().volumes().local_disk(root).is_some() {
            clock.lap(&format!("collapsing repeats of {} sources", sources.len()));
            // Never the person's own home folder, nor a folder holding it (`home_folder.rs`).
            if let Some(refusal) = self.home_folder_guard(root, &sources, HomeFolderAction::Move) {
                return Err(refusal);
            }
            clock.lap("the home-folder guard");
            // The native engine's one crossing (`wire_paths::start_native`): `x/link/` names the
            // link, ❌ never its target.
            let sources = start_natives(&sources)?;
            let destination = start_native(&destination)?;
            validate_transfer_leaves(&config.leaves, &sources, &destination)?;
            clock.lap("native paths and leaves");
            return self
                .local_move_start(
                    clock,
                    events,
                    sources,
                    destination,
                    config,
                    volume_ids,
                    lanes,
                    initiator,
                    expected_sources,
                    sides,
                )
                .await;
        }
        // A cell whose engine registers no local `root` has no `std::fs` disk to run
        // this on: its `root` is a volume, so the move is a volume move, which runs
        // the home-folder guard itself.
        let _ = (volume_ids, lanes, sides);
        self.start_volume_move(
            events,
            root.clone(),
            sources,
            root.clone(),
            start_key(&destination).wire().into_owned(),
            VolumeCopyConfig::from(&config),
            initiator,
            expected_sources,
        )
        .await
    }
}
