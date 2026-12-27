//! A swap's landing on a destination without a one-step replace
//! ([`swap_through_an_aside`]): the original renamed aside under a record, the
//! temp renamed onto its name, the aside deleted last, and how a swap the
//! transport cut off settles. Split out of `staged_write_landing.rs`, whose
//! [`Landing`] and rescue rules it shares, and whose cut-off settle
//! (`staged_write_landing_cut_off.rs`) calls its resume and give-up steps.

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use std::sync::Arc;

use super::super::super::super::in_flight_temps::{self, FileWas};
use super::super::super::super::types::{KeptLeftover, LeftoversKeptEvent};
use super::super::super::interrupted_landing::{CompareEnded, holds_bytes_of};
use super::super::super::original_look::OriginalLook;
use super::super::super::recovered_name::{AfterARefusedDelete, FinalizeFailure};
use super::super::super::volume::{DisplacedDestination, label_of};
use super::{
    CutOffAt, CutOffLanding, Landing, LandingError, Original, Patience, Resumed, cut_off, holds_our_size,
    landing_not_recorded, original_changed, rescue,
};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::log_error::LogError;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::{Volume, VolumeError};

/// The biggest file read back to tell whether the server or a person changed its date. It costs about what
/// the save's own upload did; past this, the file is kept.
const COMPARED_UP_TO: u64 = 256 * 1024 * 1024;

/// A held aside's path in its volume's spelling, made once by [`DisplacedDestination`].
fn aside_on_volume(aside: &DisplacedDestination) -> AppPathBuf {
    aside.aside_app().to_owned()
}

impl Landing {
    /// The swap's aside, recorded and not yet settled, as the destination
    /// addresses it.
    fn aside_app(&self) -> Option<AppPathBuf> {
        self.aside.as_ref().map(aside_on_volume)
    }

    /// The new bytes are at the name, so the original set aside for them goes.
    /// One the destination won't delete keeps its record, which the volume's
    /// next sweep settles: it removes an aside once the name holds a file of
    /// exactly the replacement's size.
    ///
    /// ❗ A swap that may replace one file alone ([`Landing::only_over`]) looks at
    /// it once more first: somebody's save can slip in behind the last look at the
    /// name, or through a handle another program holds, and it's nowhere else.
    pub(super) async fn discard_aside(&mut self, dest_volume: &Arc<dyn Volume>) {
        let Some(aside) = self.aside.take() else { return };
        match self.whats_aside(dest_volume, aside.aside_app()).await {
            Aside::Original => aside.discard(dest_volume).await,
            Aside::Gone => aside.forget(),
            Aside::CantSay => aside.keep_record_for_arrival(),
            Aside::NewerVersion => {
                let Some(kept_at) = aside.keep_newer_version(dest_volume).await else {
                    return;
                };
                log::warn!(
                    target: "copy",
                    "landing: somebody saved {} as it was replaced, so their version is kept at {}",
                    LogPrivate::file_path(self.final_path()),
                    LogPrivate::file_path(&kept_at),
                );
                let (Some(name), Some(kept_name)) = (label_of(self.final_path()), label_of(&kept_at)) else {
                    return;
                };
                self.state.scope().host().events().leftovers_kept(LeftoversKeptEvent {
                    volume_name: dest_volume.name().to_owned(),
                    kept: KeptLeftover::NewerVersionKept { name, kept_name },
                });
            }
        }
    }

    /// Whether the file at `aside` is the one the swap may replace.
    async fn whats_aside(&self, dest_volume: &Arc<dyn Volume>, aside: &AppPath) -> Aside {
        let Some(only) = &self.only_over else {
            return Aside::Original;
        };
        let now = match dest_volume.fresh_metadata(aside).await {
            Ok(now) => now,
            Err(VolumeError::NotFound(_)) => return Aside::Gone,
            Err(_) => return Aside::CantSay,
        };
        if only.is_still(&now) {
            return Aside::Original;
        }
        if !only.is_still_but_for_its_version(&now) {
            return self.whats_dated_anew(dest_volume, aside, only, &now).await;
        }
        // A save of the same size in the same second, or a server that makes a version from the
        // path. The new file moved too: one that kept its version says which.
        let Some(temp) = &self.temp_looked else {
            return Aside::Original;
        };
        match dest_volume.fresh_metadata(&self.final_path).await {
            Ok(landed) if temp.names_a_version() && temp.is_still(&landed) => Aside::NewerVersion,
            _ => Aside::Original,
        }
    }
}

impl Landing {
    /// The file at `aside` isn't dated as `only` is. Somebody's save does that, and so does the very move
    /// aside on a server that counts a rename as a change. The version tells, else the bytes, and ❗ with
    /// no proof it's kept: a file too many is nothing beside a save too few.
    async fn whats_dated_anew(
        &self,
        dest_volume: &Arc<dyn Volume>,
        aside: &AppPath,
        only: &OriginalLook,
        now: &FileEntry,
    ) -> Aside {
        if !only.is_still_but_for_its_date(now) {
            return Aside::NewerVersion;
        }
        if only.is_the_same_version(now) {
            return Aside::Original;
        }
        let is_small = only.size().is_some_and(|size| size <= COMPARED_UP_TO);
        let Some(held) = only.held_bytes().filter(|_| is_small) else {
            return Aside::NewerVersion;
        };
        match holds_bytes_of(dest_volume, aside, held, &self.state.stop_work).await {
            Ok(true) => Aside::Original,
            Ok(false) | Err(CompareEnded::Stopped) => Aside::NewerVersion,
            Err(CompareEnded::CutOff(_)) => Aside::CantSay,
        }
    }
}

/// What [`Landing::whats_aside`] found.
enum Aside {
    /// The file the new one was made from, as far as the server says.
    Original,
    /// Somebody saved it since.
    NewerVersion,
    Gone,
    /// The server didn't answer: the volume's next sweep asks again.
    CantSay,
}

/// A swap on a destination without a one-step replace: record where the
/// original goes, rename it aside, rename the temp onto the name it vacated,
/// and only then delete the aside. The original is whole at one of its two
/// names at every moment, so a crash between any two steps leaves it for the
/// volume's next sweep (`in_flight_sweep.rs`, `ItemKind::FileAside`): put back
/// to an empty name, or removed once the name holds the whole replacement.
///
/// ❗ Every step classifies before acting, as every landing does: a transport
/// fault cuts the swap off for the caller's wait ([`CutOffAt::SettingAside`],
/// [`CutOffAt::RenameOntoAside`]), and a refusal settles at once: a refused
/// move aside leaves the original at its name and takes the spare temp away,
/// and a refused landing puts the original back.
pub(super) async fn swap_through_an_aside(
    dest_volume: &Arc<dyn Volume>,
    mut landing: Landing,
) -> Result<(), LandingError> {
    let (state, original) = (&landing.state, &landing.final_path);
    let only = landing.only_over.as_deref().map(|look| FileWas {
        size: look.size(),
        modified_at: look.modified_at(),
    });
    let held = DisplacedDestination::hold_for_swap(state, dest_volume, landing.home(), original, landing.size, only);
    match held.await {
        Ok(aside) => landing.aside = Some(aside),
        Err(in_flight_temps::NotOnDisk) => {
            log::warn!(
                target: "copy",
                "landing: couldn't confirm the aside record for {} on disk, so it stays where it is",
                LogPrivate::file_path(landing.final_path()),
            );
            landing.discard(dest_volume).await;
            return Err(LandingError::Failed(landing_not_recorded()));
        }
    }
    set_aside(dest_volume, landing, Patience::Waits).await
}

/// Renames the original onto its recorded aside, then lands the temp.
async fn set_aside(
    dest_volume: &Arc<dyn Volume>,
    mut landing: Landing,
    patience: Patience,
) -> Result<(), LandingError> {
    let Some(aside) = landing.aside_app() else {
        return Box::pin(rename_onto_aside(dest_volume, landing, patience)).await;
    };
    match landing.original(dest_volume).await {
        Original::MayGo => {}
        // ❗ The move aside that was cut off can go through after the settle looked. Then the
        // original is whole at its aside, and the new bytes land where it was.
        Original::Changed if landing.resumed => match dest_volume.get_metadata(&aside).await {
            Ok(_) => return Box::pin(rename_onto_aside(dest_volume, landing, patience)).await,
            Err(VolumeError::NotFound(_)) => return Err(original_changed(dest_volume, landing).await),
            Err(stat) if patience == Patience::Waits && stat.transport_fault().is_some() => {
                return Err(cut_off(landing, CutOffAt::SettingAside, stat));
            }
            // Nothing says where the original is: dropped, the landing leaves its record to the
            // volume's next sweep, and the temp to the operation's cleanup.
            Err(stat) => return Err(LandingError::Failed(stat.into())),
        },
        Original::Changed => return Err(original_changed(dest_volume, landing).await),
        Original::CutOff(error) => return Err(cut_off(landing, CutOffAt::SettingAside, error)),
    }
    match dest_volume.rename(&landing.final_path, &aside, false).await {
        Ok(()) => Box::pin(rename_onto_aside(dest_volume, landing, patience)).await,
        // Nothing at the name after all: no original to keep.
        Err(VolumeError::NotFound(_)) => {
            if let Some(aside) = landing.aside.take() {
                aside.forget();
            }
            Box::pin(rename_onto_aside(dest_volume, landing, patience)).await
        }
        Err(error) if patience == Patience::Waits && error.transport_fault().is_some() => {
            Err(cut_off(landing, CutOffAt::SettingAside, error))
        }
        Err(refused) => Box::pin(after_a_refused_aside(dest_volume, landing, refused, patience)).await,
    }
}

/// The move aside answered `refused`: one stat says whether the original left
/// its name anyway (the server can act and the answer still be lost).
///
/// ❗ A stat the transport cuts off is no answer: the swap is cut off at the
/// move aside for the caller's wait, whose resume asks the aside again, and
/// then the stat settles it (#1696: read as "can't tell", a session blip left
/// the spare temp of a zip edit beside the archive).
pub(super) async fn after_a_refused_aside(
    dest_volume: &Arc<dyn Volume>,
    mut landing: Landing,
    refused: VolumeError,
    patience: Patience,
) -> Result<(), LandingError> {
    let left = match dest_volume.get_metadata(&landing.final_path).await {
        Ok(_) => AfterARefusedDelete::StillThere,
        Err(VolumeError::NotFound(_)) => AfterARefusedDelete::Gone,
        Err(stat) if patience == Patience::Waits && stat.transport_fault().is_some() => {
            return Err(cut_off(landing, CutOffAt::SettingAside, stat));
        }
        Err(stat) => {
            log::warn!(
                target: "copy",
                "landing: couldn't tell whether {} left its name after a refused move aside ({stat})",
                LogPrivate::file_path(landing.final_path()), stat = LogError(&stat),
            );
            AfterARefusedDelete::Unknown
        }
    };
    match left {
        // It moved: the original is whole at its aside, so land.
        AfterARefusedDelete::Gone => Box::pin(rename_onto_aside(dest_volume, landing, patience)).await,
        // Nothing moved: the original keeps its name, and the temp is a spare
        // copy.
        AfterARefusedDelete::StillThere => {
            log::warn!(
                target: "copy",
                "landing: {} stayed at its name after a refused move aside ({refused}); taking the temp {} away",
                LogPrivate::file_path(landing.final_path()),
                LogPrivate::file_path(landing.temp()), refused = LogError(&refused),
            );
            if let Some(aside) = landing.aside.take() {
                aside.forget();
            }
            landing.discard(dest_volume).await;
            Err(LandingError::Failed(refused.into()))
        }
        // Can't tell where the original is: its aside record waits for the
        // volume's next sweep, which puts it back to an empty name (dropping
        // the landing hands it over). The temp stays a removable copy, listed
        // for the operation's cleanup: the original is whole wherever it is.
        AfterARefusedDelete::Unknown => Err(LandingError::Failed(refused.into())),
    }
}

/// The original is aside (or there was none): rename the temp onto its name,
/// then delete the aside.
pub(super) async fn rename_onto_aside(
    dest_volume: &Arc<dyn Volume>,
    mut landing: Landing,
    patience: Patience,
) -> Result<(), LandingError> {
    match landing.take_the_name(dest_volume, false).await {
        Ok(()) => {
            landing.original_replaced();
            landing.settled();
            landing.discard_aside(dest_volume).await;
            Ok(())
        }
        Err(error) if patience == Patience::Waits && error.transport_fault().is_some() => {
            landing.original_replaced();
            Err(cut_off(landing, CutOffAt::RenameOntoAside, error))
        }
        Err(refused) => match what_a_refused_landing_left(dest_volume, &landing).await {
            AfterARefusedLanding::Landed => {
                log::info!(
                    target: "copy",
                    "landing: the rename onto {} answered {refused}, but our bytes are at the name, so it landed",
                    LogPrivate::file_path(landing.final_path()), refused = LogError(&refused),
                );
                landing.original_replaced();
                landing.landed();
                landing.discard_aside(dest_volume).await;
                Ok(())
            }
            AfterARefusedLanding::NotLanded => Err(LandingError::Failed(
                put_the_original_back(dest_volume, landing, refused).await,
            )),
            // Nothing proves either way, so nothing is put back and nothing
            // is claimed: the temp (which may be the edit's only copy) becomes
            // a recorded landing and the original keeps its aside record, and
            // the volume's next sweep settles both from what the share shows,
            // the landing first. The failure names no rescue path.
            AfterARefusedLanding::Unknown => {
                log::warn!(
                    target: "copy",
                    "landing: the rename onto {} answered {refused}, and neither its temp nor the name says whether it happened; both stay recorded for the volume's next sweep",
                    LogPrivate::file_path(landing.final_path()), refused = LogError(&refused),
                );
                if let Some(aside) = landing.aside.take() {
                    aside.keep_for_arrival();
                }
                landing.hold().await;
                landing.keep_landing();
                Err(LandingError::Failed(refused.into()))
            }
        },
    }
}

/// Where a rename onto the vacated name that answered a refusal left things.
enum AfterARefusedLanding {
    /// The new bytes are at the name: the rename happened, its answer lost.
    Landed,
    /// Provably not: the temp is still there, or the name is still empty.
    NotLanded,
    /// Neither the temp nor the name can say.
    Unknown,
}

/// Reads a refused landing's outcome without guessing. The temp answers
/// first: there means no landing, gone (with nothing of ours having discarded
/// it) means the rename happened. ❗ A temp whose stat fails says nothing, and
/// reading that as "still there" put the original back over a landing that
/// HAD happened, then reported the gone temp as where the new data was kept
/// (#591). So the name answers next: the swap emptied it, so a file of exactly
/// our size there is ours, and an empty name is no landing. Anything else
/// leaves both records for the sweep, which settles them against the name.
async fn what_a_refused_landing_left(dest_volume: &Arc<dyn Volume>, landing: &Landing) -> AfterARefusedLanding {
    match dest_volume.get_metadata(landing.temp.app()).await {
        Ok(_) => return AfterARefusedLanding::NotLanded,
        Err(VolumeError::NotFound(_)) if !landing.discard_asked => return AfterARefusedLanding::Landed,
        Err(_) => {}
    }
    if landing.discard_asked {
        return AfterARefusedLanding::Unknown;
    }
    match dest_volume.get_metadata(&landing.final_path).await {
        Ok(entry) if !entry.is_directory && !entry.is_symlink && entry.size == Some(landing.size) => {
            AfterARefusedLanding::Landed
        }
        Err(VolumeError::NotFound(_)) => AfterARefusedLanding::NotLanded,
        _ => AfterARefusedLanding::Unknown,
    }
}

/// The new bytes couldn't take the name: the original goes back to it, and
/// the temp, a spare copy then, goes. When even that rename refuses, the
/// original stays at its aside, recorded for the volume's next sweep (which
/// puts it back once the name is free), and the new bytes leave temp space to
/// a ` (recovered)` name the failure reports.
async fn put_the_original_back(
    dest_volume: &Arc<dyn Volume>,
    mut landing: Landing,
    refused: VolumeError,
) -> FinalizeFailure {
    let still_aside = match landing.aside.take() {
        Some(aside) => aside.put_back(dest_volume).await,
        None => None,
    };
    match still_aside {
        None => {
            landing.discard(dest_volume).await;
            refused.into()
        }
        Some(aside) => {
            log::warn!(
                target: "copy",
                "landing: {} couldn't take its name or give it back, so the original stays at {} for the volume's next sweep",
                LogPrivate::file_path(landing.final_path()),
                LogPrivate::file_path(aside.aside_app()),
            );
            aside.keep_for_arrival();
            rescue(dest_volume, landing, refused).await
        }
    }
}

/// [`CutOffLanding::resume`] of a move aside, with the temp still whole: the
/// aside says whether the move went through.
pub(super) async fn resume_setting_aside(dest_volume: &Arc<dyn Volume>, landing: Landing) -> Resumed {
    let Some(aside) = landing.aside_app() else {
        return rename_onto_aside(dest_volume, landing, Patience::Waits).await.into();
    };
    match dest_volume.get_metadata(&aside).await {
        // The move aside went through before the drop.
        Ok(_) => rename_onto_aside(dest_volume, landing, Patience::Waits).await.into(),
        // It never reached the server: move it now.
        Err(VolumeError::NotFound(_)) => set_aside(dest_volume, landing, Patience::Waits).await.into(),
        Err(stat) if stat.transport_fault().is_some() => Resumed::CutOff(Box::new(CutOffLanding {
            landing,
            at: CutOffAt::SettingAside,
            error: stat,
        })),
        Err(stat) => CutOffLanding {
            landing,
            at: CutOffAt::SettingAside,
            error: stat,
        }
        .give_up(dest_volume)
        .await
        .into(),
    }
}

/// [`CutOffLanding::give_up`] of the rename onto the name the original
/// vacated: the temp says whether it happened.
pub(super) async fn give_up_onto_aside(
    dest_volume: &Arc<dyn Volume>,
    mut landing: Landing,
    error: VolumeError,
) -> Result<(), FinalizeFailure> {
    match dest_volume.get_metadata(landing.temp.app()).await {
        // The rename never happened: the original goes back.
        Ok(_) => Err(put_the_original_back(dest_volume, landing, error).await),
        // Our temp is gone from a name that was empty: the rename happened,
        // when the name holds exactly what we wrote.
        Err(VolumeError::NotFound(_))
            if !landing.discard_asked
                && matches!(
                    holds_our_size(dest_volume, &landing.final_path, landing.size).await,
                    Ok(true)
                ) =>
        {
            landing.landed();
            landing.discard_aside(dest_volume).await;
            Ok(())
        }
        // Can't tell: the aside's record waits for the next sweep, which
        // settles the original against what the name holds.
        _ => Err(error.into()),
    }
}

/// Nothing proves a cut-off landing landed: a swap's original goes back to
/// its name first, so the file runs again over it as the first time.
pub(super) async fn run_again_with_the_original_home(
    dest_volume: &Arc<dyn Volume>,
    mut landing: Landing,
    error: VolumeError,
) -> Resumed {
    if let Some(aside) = landing.aside.take() {
        match dest_volume.get_metadata(&aside_on_volume(&aside)).await {
            // The move aside never happened.
            Err(VolumeError::NotFound(_)) => aside.forget(),
            _ => {
                if let Some(aside) = aside.put_back(dest_volume).await {
                    log::warn!(
                        target: "copy",
                        "landing: the original of {} couldn't go back to its name, so it stays at {} for the volume's next sweep",
                        LogPrivate::file_path(landing.final_path()),
                        LogPrivate::file_path(aside.aside_app()),
                    );
                    aside.keep_for_arrival();
                    return Resumed::Failed(error.into());
                }
            }
        }
    }
    Resumed::RunAgain(error)
}
