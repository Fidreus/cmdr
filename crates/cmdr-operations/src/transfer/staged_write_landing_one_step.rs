//! A landing whose one rename does it all, over the original or onto a free name: the swap itself
//! ([`replace_in_one_step`]), and what tells whether such a rename happened when its answer doesn't
//! say. Split out of `staged_write_landing.rs`, whose [`Landing`] and refusal rules it shares.

use std::sync::Arc;

use super::{CutOffAt, Landing, LandingError, Original, cut_off, holds_our_size, original_changed};
use cmdr_fs::log_error::LogError;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::{Volume, VolumeError};

/// A swap on a destination whose forced rename replaces a file in one step:
/// the temp is renamed over the original. A refusal left the original whole
/// (the replace happened in full or not at all), so the temp is a spare copy
/// and goes; a transport fault cuts the landing off, since the server may have
/// performed it.
///
/// ❗ A refusal is read against the temp first: a reply the server lost after
/// it performed the replace reads as a refusal too, and then the temp is gone.
/// Gone, with nothing of ours having discarded it, means the replace happened,
/// and discarding (or reporting a failure) would disown the edit that's now at
/// the name.
pub(super) async fn replace_in_one_step(
    dest_volume: &Arc<dyn Volume>,
    mut landing: Landing,
) -> Result<(), LandingError> {
    match landing.original(dest_volume).await {
        Original::MayGo => {}
        // ❗ The replace that was cut off can go through after the settle looked, and what's at
        // the name is then ours: the temp says so, as for a refusal below.
        Original::Changed if landing.resumed => match temp_is_gone(dest_volume, &landing).await {
            Ok(true) => {
                landing.original_replaced();
                landing.landed();
                return Ok(());
            }
            Ok(false) => return Err(original_changed(dest_volume, landing).await),
            Err(stat) => return Err(cut_off(landing, CutOffAt::ReplacingRename, stat)),
        },
        Original::Changed => return Err(original_changed(dest_volume, landing).await),
        Original::CutOff(error) => return Err(cut_off(landing, CutOffAt::ReplacingRename, error)),
    }
    match landing.take_the_name(dest_volume, true).await {
        Ok(()) => {
            landing.original_replaced();
            landing.settled();
            Ok(())
        }
        Err(error) if error.transport_fault().is_some() => {
            landing.original_replaced();
            Err(cut_off(landing, CutOffAt::ReplacingRename, error))
        }
        Err(refused) => {
            let gone = match temp_is_gone(dest_volume, &landing).await {
                Ok(gone) => gone,
                Err(stat) => return Err(cut_off(landing, CutOffAt::ReplacingRename, stat)),
            };
            if gone {
                log::info!(
                    target: "copy",
                    "landing: the replace onto {} answered {refused}, but its temp is gone, so it landed",
                    LogPrivate::file_path(landing.final_path()), refused = LogError(&refused),
                );
                landing.original_replaced();
                landing.landed();
                return Ok(());
            }
            landing.discard(dest_volume).await;
            Err(LandingError::Failed(refused.into()))
        }
    }
}

/// Whether the temp is provably gone from the destination, which, with
/// nothing of ours having discarded it, means a rename that answered an
/// error performed it anyway. `Err` when the transport cut the question off:
/// ❌ never read as "still there", which would report a landed file as refused.
pub(super) async fn temp_is_gone(dest_volume: &Arc<dyn Volume>, landing: &Landing) -> Result<bool, VolumeError> {
    if landing.discard_asked {
        return Ok(false);
    }
    match dest_volume.get_metadata(landing.temp.app()).await {
        Err(VolumeError::NotFound(_)) => Ok(true),
        Err(stat) if stat.transport_fault().is_some() => Err(stat),
        Ok(_) | Err(_) => Ok(false),
    }
}

/// Whether a rename onto a name that was free happened, whatever it answered: the temp is gone, and
/// a file of our size has the name. `Err` as for [`temp_is_gone`].
pub(super) async fn took_the_free_name(dest_volume: &Arc<dyn Volume>, landing: &Landing) -> Result<bool, VolumeError> {
    Ok(temp_is_gone(dest_volume, landing).await?
        && holds_our_size(dest_volume, &landing.final_path, landing.size).await?)
}
