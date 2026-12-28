//! Whether a volume delete's paths still run through folders, after it stood still.
//!
//! The walk lists everything first and then deletes by path. While it's paused, or waits for its
//! server to come back, a folder on the way can become a link, and the same path then names a
//! file in another folder. So from the first wait on, each folder is asked about once more
//! before anything in it goes, a delete the server never answered included. A delete that never
//! waited asks nothing twice, and one on a volume that holds no links asks nothing at all.
//!
//! Through the mount of a share the walk couldn't tell a link from a folder at all, and the person
//! said to go on. What the mount gives away (`share_links.rs`) still stops the delete there.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic as _};
use cmdr_fs::rt::Runtime;
use cmdr_fs::volume::{EntryKind, Volume, VolumeError};

use super::super::human_wait::HumanWaitClock;
use super::super::state::WriteOperationState;
use super::super::types::WriteOperationError;
use crate::share_links::is_given_away;
use crate::transfer::volume::failed_path_text;

/// How often one delete stood still so far: its waits for the server, and its pauses. ❗ Any of its
/// files counts one the moment its wait is over, with no lock to stand in line for, so nobody
/// trusts an answer from before it.
pub(super) struct Waits {
    for_the_server: AtomicU64,
    /// Counts the pauses that ended, whether a file met one or was asking about something.
    person: Arc<HumanWaitClock>,
}

impl Waits {
    pub(super) fn of(state: &WriteOperationState) -> Self {
        Self {
            for_the_server: AtomicU64::new(0),
            person: Arc::clone(&state.human_wait),
        }
    }

    /// A wait for the server is over: whatever the delete knew of its folders is old.
    pub(super) fn note_one(&self) {
        self.for_the_server.fetch_add(1, Ordering::SeqCst);
    }

    pub(super) fn so_far(&self) -> u64 {
        self.for_the_server.load(Ordering::SeqCst) + self.person.pauses_ended()
    }
}

/// Why a path can't be taken to lead where the walk found it.
pub(super) enum WayStop {
    /// It leads somewhere else by now.
    Changed(WriteOperationError),
    /// The server didn't say what `folder` is. ❌ Never read as "still a folder".
    Unanswered { folder: AppPathBuf, error: VolumeError },
}

/// The folders one delete goes through, and what it knows of them since it last stood still.
pub(super) struct FoldersOnTheWay {
    /// The session the walk ran on (`Volume::connection_generation`).
    session: Option<u64>,
    /// The waits [`Self::sure`] has heard of.
    waits: u64,
    waited: bool,
    /// One of those waits was for the server, so the person may read that its connection dropped.
    dropped: bool,
    /// Asked since the last wait, and still folders.
    sure: HashSet<AppPathBuf>,
}

impl FoldersOnTheWay {
    /// As the walk left them, on the session it ran on.
    pub(super) fn walked(volume: &dyn Volume, waits: &Waits) -> Self {
        Self {
            session: volume.connection_generation(),
            waits: waits.so_far(),
            waited: false,
            dropped: false,
            sure: HashSet::new(),
        }
    }

    /// Forgets what's older than the last wait, or than the session.
    fn catch_up(&mut self, volume: &dyn Volume, waits: &Waits) {
        let (session, so_far) = (volume.connection_generation(), waits.so_far());
        if session != self.session || so_far != self.waits {
            self.dropped |= session != self.session || waits.for_the_server.load(Ordering::SeqCst) > 0;
            self.session = session;
            self.waits = so_far;
            self.waited = true;
            self.sure.clear();
        }
    }

    /// Settles that `path` still leads where the walk found it, asking only after a wait and only
    /// where there can be links.
    ///
    /// # Errors
    ///
    /// [`WayStop::Changed`] that names the folder on the way that's a link by now, and [`WayStop::Unanswered`] with whatever the server answered instead.
    pub(super) async fn still_lead_to(
        &mut self,
        runtime: &Runtime,
        volume: &dyn Volume,
        sources: &HashSet<AppPathBuf>,
        waits: &Waits,
        path: &AppPath,
    ) -> Result<(), WayStop> {
        'since_the_last_wait: loop {
            self.catch_up(volume, waits);
            // A mount marks no link and gives some away, so each folder is asked about once.
            let mounted = volume.local_path().is_some();
            if !mounted && (!self.waited || !volume.backend_kind().has_symlinks()) {
                return Ok(());
            }
            let mut unsure: Vec<AppPathBuf> = Vec::new();
            let mut at = path;
            // Up to the selected item, whose own way there is the person's.
            while !sources.contains(at) {
                let Some(folder) = at.parent() else { break };
                if self.sure.contains(folder) {
                    break;
                }
                unsure.push(folder.to_owned());
                at = folder;
            }
            // From the top: below a link, every answer is the target's.
            for folder in unsure.into_iter().rev() {
                if mounted {
                    if is_given_away(runtime, volume, &folder).await {
                        let path = failed_path_text(&folder);
                        return Err(WayStop::Changed(WriteOperationError::LinkActsOnTarget { path }));
                    }
                } else {
                    match volume.entry_kind(&folder).await {
                        Ok(EntryKind::Directory) => {}
                        // The item went with its folder, which its own delete settles.
                        Err(VolumeError::NotFound(_)) => return Ok(()),
                        Ok(EntryKind::Symlink | EntryKind::File) => {
                            let path = failed_path_text(&folder);
                            return Err(WayStop::Changed(if self.dropped {
                                let volume_name = volume.name().to_owned();
                                WriteOperationError::ChangedWhileDisconnected { path, volume_name }
                            } else {
                                WriteOperationError::SourceChanged { path }
                            }));
                        }
                        Err(error) => return Err(WayStop::Unanswered { folder, error }),
                    }
                }
                // Another file's wait ended meanwhile, so this answer may be from before it.
                if waits.so_far() != self.waits {
                    continue 'since_the_last_wait;
                }
                self.sure.insert(folder);
            }
            return Ok(());
        }
    }
}
