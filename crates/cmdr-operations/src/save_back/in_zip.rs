//! The save of a file that's inside a zip, on a local disk or a server: which zip that is, and what
//! the zip edit engine's answer comes to for the save. The edit itself: `../archive_edit/save_entry.rs`.
//! `../../DETAILS.md` § "A file inside a zip".

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::ignore_poison::IgnorePoison as _;
use cmdr_fs::metadata::DosAttributes;
use cmdr_fs::volume::{EntryKind, RealPath, RoutedKind, VolumeError};

use super::{NAME_ATTEMPTS, Placing, SaveLanded, SaveOutcome, SaveRefusal, my_edit_beside};
use crate::archive_edit::{
    EntryPlace, EntrySave, EntrySaved, PlaceError, StepError, archive_and_inner, ensure_archive_writable,
    inner_path_of, rerun_through_outages, save_entry,
};
use crate::transfer::original_look::OriginalLook;
use crate::transfer::volume::PathRole;
use crate::types::{ReadOnlySide, WriteOperationError};

/// How often a save starts over because the zip changed while it ran. Each time it takes the newer
/// zip as it is, so it only gives up on a zip somebody keeps writing.
const TRIES: u32 = 3;

/// The zip a file is in.
pub(super) struct Zip {
    /// As the person knows it.
    path: AppPathBuf,
    /// The same with links followed, on a server. A local link is the mutator's to follow.
    real: AppPathBuf,
    /// The file's inner path.
    inner: String,
}

/// What's around a file.
pub(super) enum Around {
    /// Folders alone.
    Nothing,
    Zip(Zip),
    /// Nobody could say, or no save can go in there: how the save ends.
    Ended(Box<SaveOutcome>),
}

impl Placing<'_> {
    /// The zip [`Self::path`] is in. A name alone doesn't say: a folder can be called `site.zip`.
    pub(super) async fn zip_around(&self) -> Around {
        let Some((archive, _)) = archive_and_inner(self.path).filter(|(_, inner)| !inner.is_empty()) else {
            return Around::Nothing;
        };
        let volumes = [self.volume];
        let found = rerun_through_outages(self.state, &volumes, &archive, || self.find_zip(&archive)).await;
        match found {
            Ok(around) => around,
            Err(stopped) => Around::Ended(Box::new(self.ended_in_zip(stopped, &archive).await)),
        }
    }

    async fn find_zip(&self, archive: &AppPathBuf) -> Result<Around, StepError> {
        let fault = |error| StepError::at(archive, PathRole::Destination, error);
        let refused = |why| Ok(Around::Ended(Box::new(SaveOutcome::Refused(why))));
        let host = self.state.scope().host();
        let resolved = host.volumes().resolve(self.volume_id, self.path).await;
        if resolved.routed != Some(RoutedKind::Archive) {
            // Not a zip Cmdr can write in, or nobody could say: the drive itself knows which.
            return match self.volume.get_metadata(archive).await {
                Ok(entry) if entry.is_directory => Ok(Around::Nothing),
                // The disk took too long to say what the file is.
                Ok(_) if resolved.unconfirmed.is_some() => Ok(Around::Ended(Box::new(SaveOutcome::ServerAway))),
                // A zip inside a zip, or a file that's no zip any more.
                Ok(_) => refused(SaveRefusal::ZipCantChange),
                Err(VolumeError::NotFound(_)) => Ok(Around::Ended(Box::new(self.zip_gone(archive).await))),
                Err(error) => Err(fault(error)),
            };
        }
        if ensure_archive_writable(host, self.volume_id, archive, ReadOnlySide::Destination)
            .await
            .is_err()
        {
            return refused(SaveRefusal::ZipCantChange);
        }
        let Some(inner) = inner_path_of(self.path) else {
            return refused(SaveRefusal::Gone);
        };
        let real = match self.is_on_a_server() {
            false => archive.clone(),
            // ❗ The landing swaps by name, so over a link it would put the zip in the link's place.
            true => match self.volume.resolved_path(archive).await {
                RealPath::At(real) => real,
                RealPath::NotThere => return Ok(Around::Ended(Box::new(self.zip_gone(archive).await))),
                RealPath::CantSay => match self.volume.entry_kind(archive).await {
                    Ok(EntryKind::Symlink) => return refused(SaveRefusal::LinkOutOfReach),
                    Ok(_) => archive.clone(),
                    Err(VolumeError::NotFound(_)) => return Ok(Around::Ended(Box::new(self.zip_gone(archive).await))),
                    Err(error) => return Err(fault(error)),
                },
            },
        };
        // As for a file of its own (`find_original`): a rename may well replace a zip marked Read-only.
        if self.is_on_a_server() {
            match self.volume.read_attributes(&real).await {
                Ok(state) if state.dos.contains(DosAttributes::READ_ONLY) => {
                    return refused(SaveRefusal::NoPermission);
                }
                Err(error) if error.transport_fault().is_some() => return Err(fault(error)),
                Ok(_) | Err(_) => {}
            }
        }
        Ok(Around::Zip(Zip {
            path: archive.clone(),
            real,
            inner,
        }))
    }

    fn is_on_a_server(&self) -> bool {
        !self.volume.supports_local_fs_access()
    }

    /// Replaces the file `look` describes in `zip`, ❗ and no other.
    pub(super) async fn over_in(&self, zip: &Zip, look: OriginalLook) -> SaveOutcome {
        self.save_in(zip, &EntryPlace::Over(look), |_| Some(self.path.to_owned()))
            .await
    }

    /// Lands it beside [`Self::path`] in `zip`, under the first free name.
    pub(super) async fn beside_in(&self, zip: &Zip) -> SaveOutcome {
        let names: Vec<(AppPathBuf, String)> = (1..=NAME_ATTEMPTS)
            .map_while(|attempt| my_edit_beside(self.path, attempt))
            .filter_map(|path| inner_path_of(&path).map(|inner| (path, inner)))
            .collect();
        let place = EntryPlace::Beside(names.iter().map(|(_, inner)| inner.clone()).collect());
        let path_of = |inner: &str| {
            names
                .iter()
                .find(|(_, name)| name == inner)
                .map(|(path, _)| path.clone())
        };
        self.save_in(zip, &place, path_of).await
    }

    async fn save_in(
        &self,
        zip: &Zip,
        place: &EntryPlace,
        path_of: impl Fn(&str) -> Option<AppPathBuf>,
    ) -> SaveOutcome {
        if !self.has_room_to_work_on(zip).await {
            return SaveOutcome::Refused(SaveRefusal::NoLocalRoom);
        }
        let mut tries = 0;
        let saved = loop {
            tries += 1;
            let save = EntrySave {
                state: self.state,
                parent_volume_id: self.volume_id,
                archive: zip.real.clone(),
                inner: zip.inner.clone(),
                local: self.local.to_path_buf(),
                place: place.clone(),
                is_remote: self.is_on_a_server(),
                progress: self.progress.cloned(),
            };
            match Box::pin(save_entry(save)).await {
                Ok(saved) => break saved,
                // Somebody saved the zip meanwhile, this file or another one: the zip that's there
                // now has the answer. ❌ Not while a landing is up in the air, which a sweep settles.
                Err(PlaceError::Op(WriteOperationError::ArchiveChangedMeanwhile { .. }))
                    if tries < TRIES && !self.left_a_landing_open() => {}
                Err(stopped) => return self.ended_in_zip(stopped, &zip.path).await,
            }
        };
        if zip.real != zip.path {
            self.show(&zip.path).await;
        }
        match saved {
            EntrySaved::Landed { look, inner, zip } => SaveOutcome::Landed(SaveLanded {
                look,
                path: path_of(&inner).unwrap_or_else(|| self.path.to_owned()),
                owner_changed: zip.changed_hands,
                mode_changed: false,
                unsure: zip.unsure,
                place: None,
                place_seen_at: crate::rt::now(),
                entry: None,
            }),
            EntrySaved::Changed(now) => SaveOutcome::OriginalChanged { now: Some(now) },
            EntrySaved::Gone => SaveOutcome::Refused(SaveRefusal::Gone),
            EntrySaved::NotAFile => SaveOutcome::Refused(SaveRefusal::NotAFile),
            EntrySaved::Encrypted => SaveOutcome::Refused(SaveRefusal::ZipCantChange),
            EntrySaved::NoFreeName => {
                SaveOutcome::Refused(SaveRefusal::Other(Box::new(WriteOperationError::DestinationExists {
                    path: self.path.wire().into_owned(),
                })))
            }
        }
    }

    async fn show(&self, archive: &AppPath) {
        crate::archive_edit::show_the_edit(self.state.scope().host(), self.volume_id, archive).await;
    }

    /// A server's zip is worked on here: a copy of it, and the new one beside that. Asked before
    /// the first byte comes down. No answer goes ahead.
    async fn has_room_to_work_on(&self, zip: &Zip) -> bool {
        if !self.is_on_a_server() {
            return true;
        }
        let Some(size) = self
            .volume
            .get_metadata(&zip.real)
            .await
            .ok()
            .and_then(|entry| entry.size)
        else {
            return true; // the save itself meets what's wrong, and waits where that helps
        };
        let needed = size.saturating_mul(2).saturating_add(self.snapshot_size().unwrap_or(0));
        let runtime = self.state.scope().host().runtime();
        let free = runtime.spawn_blocking(move || room_here(needed));
        free.await.ok().flatten().is_none_or(|free| free >= needed)
    }

    /// [`Self::ended`], in a zip's words: what's gone then is the zip, and what can't be written is
    /// the zip as a whole.
    async fn ended_in_zip(&self, stopped: PlaceError, archive: &AppPath) -> SaveOutcome {
        // Said before `ended` looks for a changed FILE, which this isn't.
        if let PlaceError::Op(error @ WriteOperationError::ArchiveChangedMeanwhile { .. }) = stopped {
            let (state, id) = (self.state, self.volume_id);
            let error = crate::archive_edit::EditLeftovers::of(state, id, None).beside(error);
            return SaveOutcome::Refused(SaveRefusal::Other(Box::new(error)));
        }
        match self.ended(stopped, archive).await {
            SaveOutcome::Refused(SaveRefusal::Gone) => self.zip_gone(archive).await,
            SaveOutcome::Refused(SaveRefusal::Other(why)) if cant_be_rewritten(&why) => {
                SaveOutcome::Refused(SaveRefusal::ZipCantChange)
            }
            ended => ended,
        }
    }

    /// No zip at its name: gone, or set aside by a save that was cut off and about to come back.
    async fn zip_gone(&self, archive: &AppPath) -> SaveOutcome {
        self.gone_at(archive, SaveRefusal::ZipGone).await
    }

    pub(super) fn left_a_landing_open(&self) -> bool {
        !self.state.kept_landings.lock_ignore_poison().is_empty()
            || !self.state.kept_originals.lock_ignore_poison().is_empty()
    }
}

/// The free bytes where a server's zip is worked on, or `None` when nothing answered.
#[cfg(not(target_family = "wasm"))]
fn room_here(needed: u64) -> Option<u64> {
    crate::free_space::available_space(&std::env::temp_dir(), needed)
}

/// The browser build has no disk to ask.
#[cfg(target_family = "wasm")]
fn room_here(_needed: u64) -> Option<u64> {
    None
}

/// The mutator's refusals of a zip it can't rewrite without losing something else in it.
fn cant_be_rewritten(why: &WriteOperationError) -> bool {
    matches!(
        why,
        WriteOperationError::ArchiveEncryptedEntry { .. }
            | WriteOperationError::ArchiveDuplicateEntryName { .. }
            | WriteOperationError::ArchiveEntryUnderFile { .. }
    )
}

#[cfg(test)]
#[path = "in_zip_tests.rs"]
mod tests;
