//! Judges a program step by step through the step oracle
//! (`transfer/volume/safety_oracle/step.rs`): a snapshot of both stores before
//! and after every step, what the step asked for, and its terminal event; then
//! the end-of-program check. Also the hand-breaking a characterization cell
//! does between a step's settle and its after-snapshot ([`Tamper`]).

use cmdr_fs::staging::temp_sibling_name_with_uuid;
use cmdr_fs::volume::Volume;

use super::personality::Pair;
use super::program::World;
use super::scripted_volume::Side;
use super::world::{Sides, app};
use crate::transfer::volume::{Leniency, Outcome, Snapshot};
use crate::types::{WriteCancelledEvent, WriteCompleteEvent, WriteErrorEvent};

/// Both stores as they are now, read under every wrapper (nothing traced).
pub(crate) async fn snapshot(sides: &Sides) -> Snapshot {
    let mut snapshot = Snapshot::new();
    for (_, stack) in sides.all() {
        snapshot.add_store(&stack.store, sides.host()).await;
    }
    snapshot
}

/// The volumes whose personality refuses every delete.
pub(crate) fn leniency(world: &World, sides: &Sides) -> Leniency {
    let personalities = match world.pair {
        Pair::Two(a, b) => vec![(Side::A, a), (Side::B, b)],
        Pair::Same(a) => vec![(Side::A, a)],
    };
    Leniency {
        deletes_refused: personalities
            .into_iter()
            .filter(|(_, personality)| personality.deletes_fail())
            .map(|(side, _)| sides.id(side).to_owned())
            .collect(),
        sessions_gone: Vec::new(),
        deletes_refused_at: Vec::new(),
    }
}

/// The terminal event a step's operation emitted.
#[derive(Clone, Debug)]
pub(crate) enum Terminal {
    Complete(WriteCompleteEvent),
    Cancelled(WriteCancelledEvent),
    Failed(WriteErrorEvent),
}

impl Terminal {
    /// As the oracle reads it: the terminal event an operation emitted before
    /// it settled, or, for one that `settled` with none, `Silent`.
    pub(crate) fn outcome(terminal: Option<&Self>, settled: bool) -> Outcome<'_> {
        match terminal {
            Some(Self::Complete(event)) => Outcome::Complete(event),
            Some(Self::Cancelled(event)) => Outcome::Cancelled(event),
            Some(Self::Failed(event)) => Outcome::Failed(event),
            None if settled => Outcome::Silent,
            None => Outcome::NoOperation,
        }
    }
}

/// A hand-made break of the world after one step settles and before the
/// oracle looks: proof that a clause fires on a real run, not only on a
/// hand-built snapshot.
#[derive(Clone, Debug)]
pub(crate) struct Tamper {
    /// The step it follows.
    pub(crate) after_step: usize,
    pub(crate) side: Side,
    pub(crate) change: Change,
}

/// What a [`Tamper`] does to one side's store.
#[derive(Clone, Debug)]
pub(crate) enum Change {
    /// Deletes the file at the path.
    Remove(String),
    /// Replaces the file's bytes with bytes nothing else holds.
    Replace(String),
    /// Leaves a temp no event reports in the folder.
    PlantTemp(String),
    /// Leaves a user-named file with bytes nothing else holds at the path.
    PlantFile(String),
}

impl Tamper {
    pub(crate) async fn apply(&self, sides: &Sides) {
        let store = &sides.get(self.side).store;
        match &self.change {
            Change::Remove(path) => store.delete(app(path)).await.expect("the tampered file deletes"),
            Change::Replace(path) => store.replace_file_from_outside(app(path), b"tampered|".to_vec(), 0),
            Change::PlantTemp(folder) => {
                let name = temp_sibling_name_with_uuid("planted.txt", uuid::Uuid::nil());
                let path = if folder.as_str() == "/" {
                    format!("/{name}")
                } else {
                    format!("{folder}/{name}")
                };
                store
                    .import_file_at(app(&path), b"planted|".to_vec(), None)
                    .await
                    .expect("the planted temp imports");
            }
            Change::PlantFile(path) => store
                .import_file_at(app(path), b"planted-file|".to_vec(), None)
                .await
                .expect("the planted file imports"),
        }
    }
}

#[cfg(test)]
#[path = "judge_tests.rs"]
mod tests;
