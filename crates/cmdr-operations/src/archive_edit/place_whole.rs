//! Places one LOCAL file on a volume that publishes every write whole (an object store): straight
//! onto its name, with nothing staged. A temp's landing rename would be a copy and a delete there,
//! lose what the store keeps beside the bytes, and make the swap less safe than the store's own.
//!
//! The rules are `place_file.rs`'s: only over the file the look describes, a dropped server waited
//! for, a cancel that leaves the old file whole. The volume judges the name itself
//! (`Volume::publish_whole`), as close to the write as its server allows.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::{NotPublished, PublishOnto, PublishedFile, StreamLength, StreamWriteProgress, Unsure, Volume};

use super::super::journal;
use super::super::state::WriteOperationState;
use super::super::transfer::interrupted_landing::{CompareEnded, holds_the_source};
use super::super::transfer::original_look::OriginalLook;
use super::super::transfer::retry::WaitBudget;
use super::super::transfer::staged_write::LandingSource;
use super::super::transfer::volume::{PathRole, map_failure_after_wait};
use super::super::transfer::volume_outage::StartedOn;
use super::super::types::WriteOperationError;
use super::edit_error::{EditError, changed_meanwhile};
use super::outage_wait::{Next, StepError, first_or_again, wait_out};
use super::placing::{
    DressedStream, Lands, Placed, RemoteCommitProgress, RemoteProgressObserver, StagedFile, Upload, Wears, hear, io_op,
};
use cmdr_fs::volume::VolumeError;

/// Uploads `source`, `size` bytes, onto `remote_path`, and answers what landed.
///
/// ❗ A cancel answers `Cancelled` only while the server's file is certainly untouched. One that
/// comes after an upload whose answer never arrived ends as that lost connection.
pub(super) async fn place_whole(
    parent: &Arc<dyn Volume>,
    upload: &Upload<'_>,
    source: LandingSource<'_>,
    size: u64,
    remote_path: &AppPath,
    state: &Arc<WriteOperationState>,
    progress: Option<&RemoteProgressObserver>,
) -> Result<Placed, EditError> {
    let volumes = [parent];
    let budget = WaitBudget::new();
    let whole = WholeUpload {
        parent,
        lands: upload.lands,
        wears: upload.wears.clone().unwrap_or_else(Wears::nothing),
        source,
        size,
        beside: upload.access_of,
        remote_path,
        state,
        progress,
    };
    // The fault of an upload that may have landed all the same.
    let mut unanswered: Option<VolumeError> = None;
    let stopped = |unanswered: Option<VolumeError>| match unanswered {
        Some(fault) => EditError::Op(map_failure_after_wait(remote_path, PathRole::Destination, fault, None)),
        None => EditError::Cancelled,
    };
    loop {
        if state.intent().is_cancelled() {
            return Err(stopped(unanswered));
        }
        if let Some(reason) = upload.note {
            journal::note_not_rollbackable(state.scope(), reason);
        }
        let started_on = StartedOn::now(&volumes);
        let failed = match first_or_again(state, &budget, whole.publish(unanswered.is_some())).await {
            Ok(Ok(None)) => return Ok(Placed::AccessWouldChange),
            Ok(Ok(Some(landed))) => {
                return Ok(Placed::AsAsked(Box::new(StagedFile {
                    look: OriginalLook::of(&landed.entry),
                    attributes: None,
                    unsure: landed.unsure,
                    changed_hands: false,
                })));
            }
            Ok(Err(failed)) => failed,
            Err(EditError::Cancelled) => return Err(stopped(unanswered)),
            Err(ended) => return Err(ended),
        };
        if let StepError::Fault(fault) = &failed
            && fault.error.transport_fault().is_some()
        {
            unanswered = Some(fault.error.clone());
            // Whatever a later try hears, this one may have landed.
            state.landing_in_doubt.store(true, Ordering::Relaxed);
        }
        match wait_out(state, failed, &volumes, &started_on, &budget, remote_path).await {
            Next::Again => {}
            Next::Stop(EditError::Cancelled) => return Err(stopped(unanswered)),
            Next::Stop(ended) => return Err(ended),
        }
    }
}

struct WholeUpload<'a> {
    parent: &'a Arc<dyn Volume>,
    lands: Lands,
    wears: Wears,
    source: LandingSource<'a>,
    size: u64,
    /// What a new file is a copy of.
    beside: &'a AppPath,
    remote_path: &'a AppPath,
    state: &'a Arc<WriteOperationState>,
    progress: Option<&'a RemoteProgressObserver>,
}

impl WholeUpload<'_> {
    /// One try. `may_have_landed`: an earlier one got no answer, so a name that holds something
    /// else now may hold ours. `None`: [`Placed::AccessWouldChange`].
    async fn publish(&self, may_have_landed: bool) -> Result<Option<PublishedFile>, StepError> {
        let local = self.source.volume.open_read_stream(self.source.path).await;
        let stream = local.map_err(|e| StepError::Ended(io_op(&self.source.path.wire(), &e.to_string())))?;
        if let Some(observer) = self.progress {
            observer(RemoteCommitProgress::Transferring {
                bytes_done: 0,
                bytes_total: self.size,
            });
        }
        let on_progress = |progress: StreamWriteProgress| hear(progress, self.size, self.state, self.progress);
        let look;
        let is_still;
        let onto = match self.lands {
            Lands::OnAFreeName => PublishOnto::FreeName { beside: self.beside },
            Lands::OverOriginal(over) => {
                look = over;
                is_still = |now: &FileEntry| look.is_still(now);
                PublishOnto::Only(&is_still)
            }
        };
        let published = self.parent.publish_whole(
            self.remote_path,
            onto,
            StreamLength::Known(self.size),
            DressedStream::over(stream, self.wears.clone(), self.state),
            &on_progress,
        );
        match published.await {
            Ok(landed) => {
                if let Some(observer) = self.progress {
                    observer(RemoteCommitProgress::Finishing);
                }
                Ok(Some(landed))
            }
            Err(NotPublished::NotThatFile) => match may_have_landed {
                true => self.ours().await?.map(Some).ok_or_else(|| self.somebody_elses()),
                false => Err(self.somebody_elses()),
            },
            Err(NotPublished::AccessWouldChange) => Ok(None),
            // The volume's word that nothing of the server's changed.
            Err(NotPublished::Volume(VolumeError::Cancelled(_))) => Err(StepError::Ended(EditError::Cancelled)),
            Err(NotPublished::Volume(error)) => Err(StepError::at(self.remote_path, PathRole::Destination, error)),
        }
    }

    fn somebody_elses(&self) -> StepError {
        StepError::Ended(match self.lands {
            Lands::OverOriginal(_) => changed_meanwhile(self.remote_path),
            Lands::OnAFreeName => EditError::Op(WriteOperationError::DestinationExists {
                path: self.remote_path.wire().into_owned(),
            }),
        })
    }

    /// The file at the name, when it holds exactly our bytes. ❗ What it kept went with the lost
    /// answer, so nobody can say.
    async fn ours(&self) -> Result<Option<PublishedFile>, StepError> {
        let fault = |error| StepError::at(self.remote_path, PathRole::Destination, error);
        let look = async || match self.parent.fresh_metadata(self.remote_path).await {
            Ok(entry) => Ok(Some(entry)),
            Err(VolumeError::NotFound(_)) => Ok(None),
            Err(error) => Err(fault(error)),
        };
        let Some(before) = look().await? else { return Ok(None) };
        let (local, stop) = (self.source, &self.state.stop_work);
        let ours = holds_the_source(local.volume, local.path, self.size, self.parent, self.remote_path, stop).await;
        match ours {
            Ok(true) => {}
            Ok(false) => return Ok(None),
            Err(CompareEnded::Stopped) => return Err(StepError::Ended(EditError::Cancelled)),
            Err(CompareEnded::CutOff(error)) => return Err(fault(error)),
        }
        let after = look().await?;
        let ours = after.filter(|after| OriginalLook::of(&before).is_still(after));
        Ok(ours.map(|entry| PublishedFile {
            entry,
            unsure: Unsure {
                access: true,
                tags: false,
            },
        }))
    }
}
