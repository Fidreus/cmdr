//! The rename that gives a landing its name, and what its answer says about whether it did. Split out of
//! `staged_write_landing.rs`, whose [`Landing`] it's the step of.

use std::sync::Arc;

use cmdr_fs::volume::{Volume, VolumeError};

use super::super::super::super::unanswered_rename::a_disk_refused;
use super::super::super::interrupted_landing::rename_onto_a_free_name;
use super::Landing;

impl Landing {
    /// Renames the temp onto its final name. ❗ Every landing's rename goes through here, or through
    /// [`Self::take_the_free_name`]: until its answer comes, the landing is [in doubt](Self::in_doubt).
    pub(super) async fn take_the_name(
        &mut self,
        dest_volume: &Arc<dyn Volume>,
        force: bool,
    ) -> Result<(), VolumeError> {
        let was_unsure = self.is_unsure();
        (self.in_doubt, self.refused_here) = (true, false);
        let renamed = dest_volume.rename(self.temp.app(), &self.final_path, force).await;
        self.answered(dest_volume, was_unsure, &renamed);
        renamed
    }

    /// [`Self::take_the_name`] of a name that has to be free, asked again while a lost session still
    /// holds the temp of a [resumed](Self::resumed) landing open.
    pub(super) async fn take_the_free_name(&mut self, dest_volume: &Arc<dyn Volume>) -> Result<(), VolumeError> {
        let was_unsure = self.is_unsure();
        (self.in_doubt, self.refused_here) = (true, false);
        let renamed = rename_onto_a_free_name(dest_volume, self.temp.app(), &self.final_path, self.resumed).await;
        self.answered(dest_volume, was_unsure, &renamed);
        renamed
    }

    /// Nobody can say whether the temp took its name.
    fn is_unsure(&self) -> bool {
        self.in_doubt && !self.refused_here
    }

    /// What `renamed` says of a rename onto the final name, before which it [was unsure](Self::is_unsure) or not.
    fn answered(&mut self, dest_volume: &Arc<dyn Volume>, was_unsure: bool, renamed: &Result<(), VolumeError>) {
        match renamed {
            Ok(()) => self.in_doubt = false,
            Err(error) => {
                self.refused_here = !was_unsure && a_disk_refused(dest_volume.as_ref(), error);
            }
        }
    }
}
