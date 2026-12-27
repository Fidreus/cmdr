//! Turning volumes on and off: start, rescan, stop, forget, and resume, for one volume or all of
//! them. The other half of [`Index`] (what it knows and what it answers) is in `mod.rs`.

use super::error::IndexError;
use super::refusal::DriveIndexRefusal;
use super::{Index, StartOutcome};
use crate::indexing::lifecycle::state;
use cmdr_fs::volume::VolumeId;

/// The lifecycle's answer to a manual rescan, in the vocabulary a host speaks.
///
/// The two enums stay separate because they answer different questions: the
/// lifecycle's is "did the walk start", the handle's is "what do I tell the person
/// who asked". This is the one place they meet.
fn started_or_deferred(outcome: crate::indexing::lifecycle::rescan_request::RescanOutcome) -> StartOutcome {
    use crate::indexing::lifecycle::rescan_request::RescanOutcome;
    match outcome {
        RescanOutcome::Started => StartOutcome::Started,
        RescanOutcome::DeferredUntilSearchEnds => StartOutcome::DeferredUntilSearchEnds,
        RescanOutcome::DeferredUntilScanEnds => StartOutcome::DeferredUntilScanEnds,
    }
}

impl Index {
    /// Do the index's launch work: reclaim what's stranded in the data dir, then
    /// start the boot disk's index if the launch gate allows it.
    ///
    /// `fda_pending` is the host's answer to "are we still waiting for the user
    /// to decide about full disk access?" — walking protected folders before
    /// they've chosen would stack one permission prompt per folder on top of
    /// onboarding. Reports whether indexing actually started.
    ///
    /// The reclaim half runs either way (a host that indexes nothing still
    /// shouldn't carry dead databases) and off-thread, since it reads a directory
    /// and unlinks files. It lives here rather than in
    /// [`build`](crate::IndexBuilder::build) on purpose: `build` also backs the lazy
    /// no-host fallback a test binary gets, and a sweep firing there would delete
    /// a test fixture's database out from under it. This is the ONE call a host
    /// makes exactly once, at a real launch.
    pub fn start_root_at_launch(&self, fda_pending: bool) -> Result<bool, IndexError> {
        crate::indexing::host::runtime::spawn_blocking(crate::indexing::resources::retention::sweep_legacy_scheme_dbs);
        if !state::should_auto_start_indexing(Some(crate::indexing::lifecycle::master::master_enabled()), fda_pending) {
            return Ok(false);
        }
        state::start_indexing()?;
        Ok(true)
    }

    /// Turn on indexing for one volume, whatever kind of storage it is.
    ///
    /// The index routes by the volume's own facts: the boot disk and local
    /// external drives run the guarded local walk, a phone walks over PTP, and a
    /// share walks over its `Volume` trait behind a direct-session gate that can
    /// refuse with a reason the host can act on. A volume that's already indexing
    /// reports [`StartOutcome::Started`], so calling this twice is safe; one whose
    /// index died is rebuilt from scratch, because the index is a disposable
    /// cache.
    ///
    /// This is also where the drive's own database learns that the user turned it
    /// on. Every per-drive enable in the app arrives here, whatever the transport,
    /// and a search-driven walk never does — so the marker written here means "the
    /// user asked for this drive" and nothing else. `state::record_drive_index_enabled`
    /// says why it's written before the start rather than after it.
    pub async fn start_volume(&self, volume_id: &VolumeId) -> Result<StartOutcome, IndexError> {
        use cmdr_fs::volume::VolumeScheme;
        // A cloud drive's folder is on the boot disk, so `root`'s index already
        // holds it (`paths/DETAILS.md` § routing). Refused by scheme, registered
        // or not, and before anything is recorded: an unregistered one used to
        // fall through to the SMB gate's "isn't connected" (`ERR-T52CG`), and a
        // registered one to a second, never-read index of the same files.
        if VolumeScheme::of(volume_id.as_str()) == VolumeScheme::Cloud {
            log::info!(target: "indexing", "start_volume: refusing '{volume_id}', a cloud drive is indexed with the boot disk");
            return Ok(StartOutcome::Refused(DriveIndexRefusal::CloudDrive));
        }
        // ❗ A registered volume no drive index can serve is refused FIRST: before
        // the enable is recorded (the marker would name a drive nobody could have
        // asked for) and before a search walk's writer-only instance on it is
        // promoted to a full scan. `can_be_indexed` is the answer the volume
        // switcher offers indexing on, so this door refuses exactly where it says
        // no. An unregistered id (an offline share) can't be asked, and keeps its
        // recorded intent below.
        if crate::indexing::host::volumes::current()
            .get(volume_id)
            .is_some_and(|volume| !volume.capabilities().can_be_indexed)
        {
            log::info!(target: "indexing", "start_volume: refusing '{volume_id}', no drive index can serve its backend");
            return Ok(StartOutcome::Refused(DriveIndexRefusal::NotIndexable));
        }
        // ❌ Not `is_active`: a volume with a teardown claimed on it reads active
        // right up to the moment it stops, and short-circuiting there answers
        // "already indexing" to the very request that has to bring it back.
        if state::is_active_and_staying(volume_id) {
            // Active isn't the same as indexed: a search-driven walk leaves a
            // writer with no scan and no watcher behind it, and so does a first
            // scan somebody stopped. Returning `Started` there would swallow the
            // request for the very walk this call is asking for, so route it to
            // the scan instead — which is what a first full walk is.
            if state::awaits_its_first_scan(volume_id) && crate::indexing::lifecycle::master::master_enabled() {
                state::record_drive_index_enabled(volume_id);
                return Ok(started_or_deferred(state::force_scan(volume_id)?));
            }
            return Ok(StartOutcome::Started);
        }
        // The master switch outranks every per-volume choice, so it's answered
        // here, once, rather than differently by each transport's own gate.
        if !crate::indexing::lifecycle::master::master_enabled() {
            log::info!(target: "indexing", "start_volume: refusing '{volume_id}', drive indexing is off in settings");
            return Ok(StartOutcome::IndexingDisabled);
        }
        // A failed index can't resume in place (its writer and manager are torn
        // down while the instance stays registered), so the retry is a rebuild.
        // Ordered before the record below, because the rebuild deletes the database
        // the marker lives in.
        if state::is_failed(volume_id) {
            state::clear_index(volume_id, crate::volume_files::Removal::IndexRebuild)?;
        }
        // ⚠️ **Before the transport dispatch below, deliberately.** A share that's
        // asleep, off the network, or wanting credentials refuses at its own gate,
        // and the user's "yes" has to survive that: the persisted marker is what
        // `resume_smb_index_if_enabled` reads when the share comes back, so an
        // after-success write would mean the choice was never recorded and the
        // share stays dark until somebody notices and asks again. ❌ Don't tidy
        // this into the success arms; `cover::cold_drive_tests::intent::
        // turning_indexing_on_for_an_offline_share_records_the_choice_anyway`
        // guards it, and `record_drive_index_enabled` carries the other two reasons.
        state::record_drive_index_enabled(volume_id);

        // Routed by the id's scheme, which names the owning transport whether or
        // not the drive is connected right now. ❗ Not by the registered backend:
        // a phone still waiting for its USB debugging tap has no registration, and
        // routing on one sent it to the SMB gate (`ERR-JUCNB`). Exhaustive on
        // purpose, so a new scheme has to say where it goes.
        match VolumeScheme::of(volume_id.as_str()) {
            VolumeScheme::Root => {
                state::start_indexing()?;
                Ok(StartOutcome::Started)
            }
            VolumeScheme::Mtp | VolumeScheme::Adb => Self::start_phone(volume_id),
            VolumeScheme::Smb => Ok(Self::start_share(volume_id).await),
            // Refused at the top, before the record; this arm only keeps the
            // match exhaustive with the same answer.
            VolumeScheme::Cloud => Ok(StartOutcome::Refused(DriveIndexRefusal::CloudDrive)),
            // A local drive, or a mount whose id doesn't say what it is (a `path-`
            // network mount): the local-external walk takes it if the mount is a
            // local disk, and the SMB gate gets the rest. The server schemes land
            // here only when unregistered, since a registered one was refused
            // above, and the gate answers `NotConnected` for them.
            VolumeScheme::Local
            | VolumeScheme::Path
            | VolumeScheme::Favorite
            | VolumeScheme::Sftp
            | VolumeScheme::Webdav
            | VolumeScheme::S3
            | VolumeScheme::Nfs
            | VolumeScheme::Unknown => {
                use crate::indexing::transports::local_external::index::{
                    LocalExternalEnable, start_indexing_for_local_external,
                };
                match start_indexing_for_local_external(volume_id.clone()).await? {
                    LocalExternalEnable::Started => return Ok(StartOutcome::Started),
                    LocalExternalEnable::NotLocalExternal => {}
                }
                Ok(Self::start_share(volume_id).await)
            }
        }
    }

    /// Start a phone's index, over MTP or ADB by its id. A phone that isn't
    /// connected is refused as `NotConnected`: neither transport has a session to
    /// upgrade, so being registered is the whole precondition.
    fn start_phone(volume_id: &VolumeId) -> Result<StartOutcome, IndexError> {
        if crate::indexing::host::volumes::current().get(volume_id).is_none() {
            log::info!(target: "indexing", "start_volume: refusing '{volume_id}', the phone isn't connected");
            return Ok(StartOutcome::Refused(DriveIndexRefusal::NotConnected));
        }
        use cmdr_fs::volume::VolumeScheme;
        if VolumeScheme::of(volume_id.as_str()) == VolumeScheme::Mtp {
            crate::indexing::transports::mtp::index::start_indexing_for_mtp(volume_id.clone())?;
        } else {
            crate::indexing::transports::adb::start_indexing_for_adb(volume_id)?;
        }
        Ok(StartOutcome::Started)
    }

    /// Start a share's index behind the SMB gate, which upgrades an OS mount to a
    /// direct session or refuses with the reason it couldn't.
    async fn start_share(volume_id: &VolumeId) -> StartOutcome {
        match crate::indexing::transports::smb::index::start_indexing_for_smb(volume_id.clone()).await {
            Ok(()) => StartOutcome::Started,
            Err(reason) => StartOutcome::Refused(reason),
        }
    }

    /// Index one volume again from scratch.
    ///
    /// An already-indexing volume gets a fresh full walk. One that isn't indexing
    /// yet is started first, and then gets the same walk: ❗ a start alone doesn't
    /// promise one, since a trait-scanned volume with a finished index on disk
    /// resumes into Stale and waits for exactly this call. A start that did begin a
    /// walk answers `Started` here too (`AlreadyScanning`), so nothing walks twice.
    pub async fn rescan_volume(&self, volume_id: &VolumeId) -> Result<StartOutcome, IndexError> {
        if !state::is_active(volume_id) {
            let started = self.start_volume(volume_id).await?;
            if started != StartOutcome::Started {
                return Ok(started);
            }
        }
        Ok(started_or_deferred(state::force_scan(volume_id)?))
    }

    /// Stop the walk that's running on a volume, keeping its index and its
    /// watcher alive.
    pub fn stop_scan(&self, volume_id: &VolumeId) -> Result<(), IndexError> {
        state::stop_scan(volume_id).map_err(Into::into)
    }

    /// Turn indexing off for a volume at the user's explicit request.
    ///
    /// Stops the walk and the watcher and keeps the database, so turning it back
    /// on resumes rather than rescans, and records the choice so a later
    /// reconnect doesn't quietly turn back on what the user turned off.
    pub fn disable_volume(&self, volume_id: &VolumeId) -> Result<(), IndexError> {
        state::disable_drive_index_persist_intent(volume_id).map_err(Into::into)
    }

    /// Forget a volume's index entirely: stop it and delete its database, so the
    /// disk comes back and a future start does a clean first walk.
    ///
    /// The folder-importance database goes with it, since it scores the folders of
    /// the index being forgotten. The media index stays: what it holds is hours of
    /// work, and turning the drive's indexing back on picks it up again.
    pub fn forget_volume(&self, volume_id: &VolumeId) -> Result<(), IndexError> {
        state::clear_index(volume_id, crate::volume_files::Removal::Forgotten).map_err(Into::into)
    }

    /// Forget every volume's index: stop whatever is running and delete every
    /// index database on disk, live or not.
    ///
    /// The whole-index sibling of [`forget_volume`](Self::forget_volume), for the
    /// user who asks to reclaim the disk rather than to be rid of one drive. It
    /// reaches databases no volume has an instance for, which is the only way to
    /// clear what a search's walk left behind on a machine that indexes nothing.
    ///
    /// **Blocking**: draining a running volume's writer can take seconds, and
    /// this drains them one after another. Never call it on a thread the
    /// interface is waiting on.
    pub fn forget_all_volumes(&self) -> Result<(), IndexError> {
        state::clear_every_index().map_err(Into::into)
    }

    /// A removable drive is going away: stop indexing it if it's the kind that
    /// has to stop, and answer only once the index has let go of the drive, or
    /// once `wait_at_most` has run out.
    ///
    /// Only a locally-attached external drive is stopped here: it's the one
    /// holding a filesystem watcher that can wedge an unmount. Shares and phones
    /// tear down through their own disconnect paths and stay browsable offline,
    /// so stopping them here would fight those.
    ///
    /// ❗ [`RemovableStop::StillReleasing`](crate::RemovableStop::StillReleasing) means the drive is NOT safe to
    /// unmount. `wait_at_most` counts from the call, the drain included, so a
    /// host can hand it the same deadline it puts on the call.
    ///
    /// **Blocking**: draining the writer can take seconds. Never call it on a
    /// thread the interface is waiting on.
    pub fn stop_removable_volume(
        &self,
        volume_id: &VolumeId,
        wait_at_most: std::time::Duration,
    ) -> crate::RemovableStop {
        state::stop_removable_volume(volume_id, wait_at_most)
    }

    /// A volume's mount point moved while it stayed mounted (the user renamed a
    /// drive), and the host already serves it at its new root. Follow it there,
    /// answering whether its index did.
    ///
    /// The index restarts at the new root and keeps its database: rows are
    /// mount-relative, so nothing in it changes, and nothing is deleted on the
    /// move's account. What a start always costs follows (a completed drive
    /// reconciles in place), which is also what catches up on the changes nobody
    /// heard while the old path stood empty.
    ///
    /// `false` when there's nothing to follow: the volume isn't indexing, already
    /// sits at that root, or reads through the host's `Volume` (a share or a
    /// phone), which the host re-roots on its own.
    ///
    /// **Blocking**: draining the running index can take seconds. Never call it on
    /// a thread the interface is waiting on.
    pub fn follow_volume_move(&self, volume_id: &VolumeId) -> bool {
        let Some(volume) = crate::indexing::host::volumes::current().get(volume_id) else {
            return false;
        };
        state::follow_the_move(volume_id, volume.root().to_owned())
    }

    /// Apply the master drive-indexing switch. Off stops every volume that's
    /// indexing; on only moves the gate, and
    /// [`drives_to_resume`](Self::drives_to_resume) says which volumes the host
    /// should start.
    ///
    /// Neither direction touches per-volume choices, so they survive any number
    /// of toggles.
    pub fn set_indexing_enabled(&self, enabled: bool) {
        // The gate moves first in both directions: on, so the starts that follow
        // pass it; off, so a concurrent reconnect can't slip in behind the stop.
        crate::indexing::lifecycle::master::set_master_enabled(enabled);
        if !enabled {
            crate::indexing::lifecycle::master::stop_every_drive();
        }
    }

    /// Every volume that should be indexing now that the master switch is back
    /// on, and isn't already.
    ///
    /// A volume the user never turned on, or explicitly turned off, isn't in the
    /// list: this is what makes the master switch restore choices rather than
    /// turn on everything.
    pub fn drives_to_resume(&self) -> Vec<VolumeId> {
        crate::indexing::lifecycle::master::drives_to_resume()
    }

    /// A share came back after a disconnect; resume its index if its own settings
    /// say it should be indexing. A no-op otherwise.
    pub fn resume_after_reconnect(&self, volume_id: VolumeId) {
        crate::indexing::transports::smb::index::resume_smb_index_if_enabled(volume_id);
    }
}
