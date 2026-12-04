//! What a step's terminal event accounts for among the engine-chosen names
//! the after snapshot holds: the step oracle's clauses 1, 7, and 8 read it.

use std::collections::{BTreeMap, BTreeSet};

use super::Outcome;
use crate::types::{StagedLeftovers, WriteOperationError};

/// The engine-chosen names an outcome accounts for: by path (a rescue's
/// `kept_at`, a recovered original), and by group (`count` per volume, since a
/// group names one example of many).
// DEFAULT-OK: an outcome that reports nothing accounts for nothing.
#[derive(Default)]
pub(super) struct Accounts {
    pub(super) paths: BTreeSet<String>,
    /// Per volume name: every group's count, and the new-data groups' alone.
    groups: BTreeMap<String, (u32, u32)>,
}

impl Accounts {
    pub(super) fn of(outcome: Outcome<'_>) -> Self {
        let mut accounts = Self::default();
        match outcome {
            Outcome::Cancelled(event) => {
                accounts.add_groups(&event.rollback.staged_leftovers);
                for recovered in &event.rollback.recovered {
                    accounts.paths.insert(recovered.kept_at.clone());
                }
            }
            Outcome::Failed(event) => accounts.add_error(&event.error),
            Outcome::Complete(_) | Outcome::NoOperation | Outcome::Silent => {}
        }
        accounts
    }

    fn add_groups(&mut self, groups: &[StagedLeftovers]) {
        for group in groups {
            let (all, new_data) = self.groups.entry(group.volume_name.clone()).or_default();
            *all += group.count;
            if group.fate.holds_new_data() {
                *new_data += group.count;
            }
        }
    }

    fn add_error(&mut self, error: &WriteOperationError) {
        match error {
            WriteOperationError::NewDataKeptAt { kept_at, .. } => {
                self.paths.insert(kept_at.clone());
            }
            WriteOperationError::OriginalsKeptAside { cause, recovered } => {
                for original in recovered {
                    self.paths.insert(original.kept_at.clone());
                }
                self.add_error(cause);
            }
            WriteOperationError::NewFilesKept { cause, kept } => {
                self.add_groups(kept);
                self.add_error(cause);
            }
            WriteOperationError::SourceNotRemoved { cause, .. } => self.add_error(cause),
            _ => {}
        }
    }

    /// Every group's count on `volume`.
    pub(super) fn all_groups(&self, volume: &str) -> u32 {
        self.groups.get(volume).map_or(0, |(all, _)| *all)
    }

    /// The new-data groups' count on `volume`.
    pub(super) fn new_data_groups(&self, volume: &str) -> u32 {
        self.groups.get(volume).map_or(0, |(_, new_data)| *new_data)
    }
}
