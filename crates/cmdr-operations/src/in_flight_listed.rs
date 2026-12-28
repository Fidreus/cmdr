//! The operation's own in-memory lists of what it has in flight, one per spelling a producer holds
//! its paths in ([`Listed`]).

use std::path::PathBuf;

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::ignore_poison::IgnorePoison;

use crate::state::WriteOperationState;

/// Drops `temp` from the operation's in-memory list of a volume's temps
/// (`WriteOperationState::in_flight_volume_temps`).
pub(crate) fn unlist_volume_temp(state: &WriteOperationState, temp: &AppPath) {
    state
        .in_flight_volume_temps
        .lock_ignore_poison()
        .retain(|listed| **listed != *temp);
}

/// Where a producer holds what it recorded ([`TrackedRecord`](super::TrackedRecord)'s `A`), and the
/// operation's in-memory temp list that spelling goes on: the local engine's
/// native paths on `in_flight_temps`, a volume engine's app paths on
/// `in_flight_volume_temps`.
pub(crate) trait Listed: Clone + PartialEq {
    /// Puts this temp on its list.
    fn list(self, state: &WriteOperationState);
    /// Takes this temp off its list.
    fn unlist(&self, state: &WriteOperationState);
}

impl Listed for PathBuf {
    fn list(self, state: &WriteOperationState) {
        state.in_flight_temps.lock_ignore_poison().push(self);
    }

    fn unlist(&self, state: &WriteOperationState) {
        state
            .in_flight_temps
            .lock_ignore_poison()
            .retain(|listed| listed != self);
    }
}

impl Listed for AppPathBuf {
    fn list(self, state: &WriteOperationState) {
        state.in_flight_volume_temps.lock_ignore_poison().push(self);
    }

    fn unlist(&self, state: &WriteOperationState) {
        unlist_volume_temp(state, self);
    }
}
