//! Creates a new file holding given bytes under the first free numbered name in
//! a directory, as one managed instant op: the engine half of "paste clipboard
//! content as a file" (the clipboard half is `clipboard/paste_file.rs`).
//!
//! Naming/dedup reuses the ONE ` (N)` convention via `cmdr_fs::numbered_names`
//! (the same helper `hold_unique_name` uses): the loop tries `<stem>.<ext>`,
//! `<stem> (1).<ext>`, … moving on at the TYPED `VolumeError::AlreadyExists`,
//! which the landing itself answers with, so a name taken meanwhile is never
//! replaced. It works on any writable volume (local or network).
//!
//! ❗ The bytes stage on a `.cmdr-tmp-*` sibling first ([`place`]): a phone unplugged
//! or a share dropped mid-upload takes the clean-up down with it, and half a
//! screenshot stayed there as `pasted.png`. What the drop left of it goes to the background
//! clean-up once the volume is back ([`hand_off_temps`]).

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::numbered_names::numbered_name;

use cmdr_fs::volume::{Volume, VolumeError, VolumeId, root_volume_id};
use cmdr_operation_log::types::{EntryType, Initiator, OpKind};
use std::sync::Arc;

use super::host::AnnouncedOnVolume;
use super::in_flight_temps::VolumeHome;
use super::mutation_error::MutationError;
use super::routed_writes::route_serving;
use super::state::WriteOperationState;
use super::transfer::leftover_cleanup::{LeftBehind, finish_in_background};
use super::transfer::staged_write::{LandingError, StagedWrite};
use super::transfer::volume::failed_path_text;
use super::types::WriteOperationType;

impl super::Operations {
    /// Writes `bytes` into `dir` as `<stem>.<ext>` (numbered on collision) and
    /// returns the name it took. `dir` is already tilde-expanded by the caller, and each
    /// candidate joins under it the app path's way (`wire_paths::app_child`): on Windows a
    /// `Path::join` put a `\` between a POSIX volume's folder and the name (`/share\pasted.png`,
    /// one name in `/`).
    ///
    /// The write loops candidate names from `cmdr_fs::numbered_names`, trying the next on the
    /// typed `AlreadyExists` ([`place`]). Emits the create synthetic listing diff on success so the
    /// new file lands in the pane and the cursor-land plumbing works like mkfile.
    pub async fn create_numbered_file(
        &self,
        volume_id: Option<VolumeId>,
        dir: &AppPath,
        stem: &str,
        ext: &str,
        bytes: &[u8],
        initiator: Initiator,
    ) -> Result<String, MutationError> {
        let volume_id_str = volume_id.clone().unwrap_or_else(root_volume_id);
        self.adopt_unregistered(&volume_id_str).await;
        // The stem and extension are typed text: read literally, in the volume's alphabet.
        let namer = self.namer_of_volume(&volume_id_str);
        // A route (inside a `.zip`, or a repo's `.git/<category>/` trees) serves `dir`
        // read-only; the drive underneath would take a real file there.
        let first_candidate = crate::wire_paths::typed_child(dir, &numbered_name(stem, Some(ext), 0), namer)
            .map_err(|reason| MutationError::NameNotAllowed { reason })?;
        if let Some(routed) = route_serving(self.host(), &volume_id_str, &first_candidate).await {
            return Err(routed.mutation_refusal());
        }
        // Plain `get`: the route gate above sent an in-zip or `.git` folder away.
        let Some(volume) = self.host().volumes().get(&volume_id_str) else {
            return Err(super::mutation_error::unregistered_volume_refusal(
                self.host().volumes(),
                volume_id_str,
                failed_path_text(dir),
            )
            .await);
        };

        // Route through the managed `CreateFile` instant op (David-approved bypass routing): the
        // write is a real mutation, so it registers a brief `Running` record, marks
        // the volume busy, and — via the journal bracket — records a one-item
        // `CreateFile` operation exactly like mkfile, without a bespoke recorder. It
        // journals under the REAL volume id (`"root"` for the local drive), so a write
        // onto SMB / MTP is captured too.
        let descriptor = super::create::instant_descriptor(
            self.host(),
            cmdr_operation_log::new_operation_id(),
            WriteOperationType::CreateFile,
            volume_id.as_ref(),
            stem,
        );
        let op_id = descriptor.operation_id.clone();
        // The op's own scope on the engine, which journals it: an instant op has no
        // state to carry one.
        let scope = self.op_scope();
        super::journal::open_volume_op(&scope, &op_id, OpKind::CreateFile, initiator, &volume_id_str, None, 1);

        // Its state waits for nothing: a drop fails the paste at once (`instant_outage.rs`,
        // "Not covered").
        let state = self.instant_state();
        // The whole write runs INSIDE the managed op so its `Running` record brackets
        // the retries.
        let write = async {
            let mut counter: u32 = 0;
            loop {
                let name = numbered_name(stem, Some(ext), counter);
                // The volume call's and the journal's app path, made once.
                let path_app = crate::wire_paths::typed_child(dir, &name, namer)
                    .map_err(|reason| MutationError::NameNotAllowed { reason })?;
                // Register the destination with the downloads watcher's ignore set
                // before the syscall (no-op outside ~/Downloads, and for a volume with no
                // local twin).
                let announced = self.host().announce_app_on(volume.as_ref(), &path_app);
                match place(&state, (&volume, &volume_id_str), announced, bytes).await {
                    Ok(()) => break Ok::<(AppPathBuf, String), MutationError>((path_app, name)),
                    Err(VolumeError::AlreadyExists(_)) => {
                        counter = counter
                            .checked_add(1)
                            .ok_or(MutationError::AlreadyExists { name: name.clone() })?;
                    }
                    // Every other refusal is the volume's own, and `VolumeError`
                    // carries the path and the reason the frontend already words.
                    Err(error) => return Err(MutationError::Volume { error }),
                }
            }
        };
        // Journaled inside the instant op, so the queue never drops an operation the
        // history still calls running (`DETAILS.md` § "Managed instant ops").
        let write_and_journal = async {
            let result = write.await;
            let endings = super::endings::Endings::default();
            endings.mutation_failed(result.as_ref().err());
            super::journal::journal_instant_create(
                &scope,
                OpKind::CreateFile,
                EntryType::File,
                &volume_id_str,
                result.as_ref().ok().map(|(path_app, _)| &**path_app),
                // An undo leaves a pasted file: its size alone wouldn't show an edit of the same length.
                None,
                &endings,
            );
            result
        };
        let result = self
            .manager()
            .run_instant(descriptor, Arc::clone(&state), write_and_journal)
            .await;
        hand_off_temps(&state, &volume, &volume_id_str);
        let (new_path_app, final_name) = result?;

        // Synthetic listing diff so the new file appears and the FE cursor-lands
        // (mirrors create_file). Local-FS volumes only.
        // Under its own folder, as `create`'s `CreatedEntry` files it.
        // A local-FS volume's entry patches at the native spelling its stat takes.
        if super::create::should_emit_synthetic_diff(self.host(), volume_id.as_ref())
            && let Ok(new_path) = crate::wire_paths::start_native(&new_path_app)
            && let Some(parent) = new_path.parent()
        {
            super::create::patch_listings_after_create(self.host(), volume_id.as_ref(), &new_path, parent);
        }

        Ok(final_name)
    }
}

/// Leaves the scratch files the volume didn't let go of (a drop takes the clean-up down with it) to the
/// background clean-up, as a copy's end does: no loop of an operation comes back for them.
fn hand_off_temps(state: &Arc<WriteOperationState>, volume: &Arc<dyn Volume>, volume_id: &VolumeId) {
    // The app is quitting: the next launch's sweep has their records.
    if state.backend_abort.is_cancelled() {
        return;
    }
    let out = std::mem::take(&mut *state.in_flight_volume_temps.lock_ignore_poison());
    let left = LeftBehind {
        out,
        ..LeftBehind::default()
    };
    finish_in_background(volume, state, Some(VolumeHome::new(volume_id)), left);
}

/// Puts `bytes` at `at`, whole or not at all, and answers `AlreadyExists` where something holds
/// the name.
async fn place(
    state: &Arc<WriteOperationState>,
    (volume, volume_id): (&Arc<dyn Volume>, &VolumeId),
    at: AnnouncedOnVolume<'_>,
    bytes: &[u8],
) -> Result<(), VolumeError> {
    let path = at.path();
    if volume.create_file_stages_itself() {
        return volume.create_file(path, bytes).await;
    }
    // Before the bytes go up, so the second paste into a folder costs no second upload. The
    // landing asks again, for good.
    match volume.get_metadata(path).await {
        Err(VolumeError::NotFound(_)) => {}
        Ok(_) => return Err(VolumeError::AlreadyExists(failed_path_text(path))),
        Err(error) => return Err(error),
    }
    let staged = StagedWrite::begin_generated(state, &**volume, at, false, Some(volume_id));
    if let Err(error) = volume.create_file(staged.target_app(), bytes).await {
        staged.abandon(volume).await;
        return Err(error);
    }
    match staged.commit(volume, bytes.len() as u64).await {
        Ok(()) => Ok(()),
        Err(LandingError::CutOff(cut_off)) => cut_off.give_up(volume).await.map_err(|failure| failure.error),
        // It can't rename, so nothing can be staged there. The landing took the temp away.
        Err(LandingError::Failed(failure)) if matches!(failure.error, VolumeError::NotSupported) => {
            volume.create_file(path, bytes).await
        }
        Err(LandingError::Failed(failure)) => Err(failure.error),
    }
}

#[cfg(test)]
#[path = "create_numbered_tests.rs"]
mod tests;
