//! What a step's terminal event accounts for among the engine-chosen names
//! the after snapshot holds: the step oracle's clauses 1, 2, 5, 7, and 8 read it.

use std::collections::{BTreeMap, BTreeSet};

use super::super::snapshot::is_at_or_under;
use super::Outcome;
use crate::types::{RecoveredOriginal, StagedLeftovers, WriteOperationError};

/// The engine-chosen names an outcome accounts for: by path (a rescue's
/// `kept_at`, a recovered original), and by group (`count` per volume, since a
/// group names one example of many).
// DEFAULT-OK: an outcome that reports nothing accounts for nothing.
#[derive(Default)]
pub(super) struct Accounts {
    paths: BTreeSet<String>,
    /// Per original path: the asides the outcome names it kept at (a
    /// `RecoveredOriginal`), so clauses 2 and 5 find an archive's entries there.
    kept_aside: BTreeMap<String, BTreeSet<String>>,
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
                    accounts.add_recovered(recovered);
                }
            }
            Outcome::Failed(event) => accounts.add_error(&event.error),
            Outcome::Complete(_) | Outcome::NoOperation | Outcome::Silent => {}
        }
        accounts
    }

    fn add_recovered(&mut self, original: &RecoveredOriginal) {
        self.paths.insert(original.kept_at.clone());
        self.kept_aside
            .entry(original.path.clone())
            .or_default()
            .insert(original.kept_at.clone());
    }

    /// Whether the outcome names `path`: it sits at or under a path the
    /// outcome reports (a folder kept at its aside holds the original's files,
    /// and an archive's entries ride its file).
    pub(super) fn names(&self, path: &str) -> bool {
        self.paths.iter().any(|reported| is_at_or_under(path, reported))
    }

    /// Where the outcome says the original at `path` is kept, if it names any.
    pub(super) fn kept_asides(&self, path: &str) -> impl Iterator<Item = &str> {
        self.kept_aside.get(path).into_iter().flatten().map(String::as_str)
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
                    self.add_recovered(original);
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
