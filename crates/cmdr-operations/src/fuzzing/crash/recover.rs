//! The next launch: a new engine over a crash's volumes, which claims the ledger file the crash
//! left and sweeps. Everything of it is new: the runtime, the stores, the wrappers, the engine, and
//! the ledger folder.

use std::sync::Arc;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::TestDir;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::{HeldImage, Volume, VolumeId};
use tokio::runtime::Runtime;

use super::capture::{CrashState, CrashWatch, Keep, WatchedSide};
use crate::fuzzing::personality::{Pair, SideStack};
use crate::fuzzing::scripted_volume::{CallTrace, Side};
use crate::fuzzing::world::{SIDE_A_ID, SIDE_B_ID};
use crate::host::testing::RecordingEngineEvents;
use crate::in_flight_temps::{LogTape, Recorded, write_ledger_folder};
use crate::testing::TestOperations;
use crate::transfer::volume::{KeptNotice, Snapshot};
use crate::types::KeptLeftover;

/// Where the launches of one program run: a runtime and a data folder, used one after another.
pub(crate) struct Launches {
    runtime: Runtime,
    data_dir: TestDir,
}

/// What a launch left.
pub(crate) struct Swept {
    pub(crate) after: Snapshot,
    pub(crate) notices: Vec<KeptNotice>,
    /// What the ledger still waits to settle.
    pub(crate) recorded: Vec<Recorded>,
    /// The states this launch could have died in, when asked for.
    pub(crate) states: Vec<CrashState>,
}

/// Whether a launch keeps the states it could die in itself.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MayDie {
    Yes,
    No,
}

impl Launches {
    pub(crate) fn new() -> Self {
        Self {
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a current-thread runtime"),
            data_dir: TestDir::new("crash-ledger"),
        }
    }

    /// What `stores` hold, as the oracle reads them.
    pub(crate) fn snapshot(&self, pair: Pair, stores: &[(Side, HeldImage)]) -> Snapshot {
        let host = VolumeHost::builder().runtime(self.runtime.handle().clone()).build();
        let trace = Arc::new(CallTrace::default());
        let stacks = stacks(pair, stores, &trace);
        self.runtime.block_on(snapshot(&stacks, &host))
    }

    /// The volumes and the data folder as a launch finds them: `stores` in new stacks, and `ledger`
    /// in the ledger's file.
    fn prepare(
        &self,
        pair: Pair,
        stores: &[(Side, HeldImage)],
        ledger: &[u8],
        trace: &Arc<CallTrace>,
    ) -> Vec<(Side, SideStack)> {
        write_ledger_folder(&self.data_dir, ledger);
        stacks(pair, stores, trace)
    }

    /// What a launch would find, and the folder its ledger is in, with nothing launched.
    #[cfg(test)]
    pub(super) fn before_a_launch(
        &self,
        pair: Pair,
        stores: &[(Side, HeldImage)],
        ledger: &[u8],
    ) -> (Vec<(Side, SideStack)>, &std::path::Path) {
        let stacks = self.prepare(pair, stores, ledger, &Arc::new(CallTrace::default()));
        (stacks, &self.data_dir)
    }

    /// Launches over `stores` with `ledger` in the data folder, and waits for the sweep.
    pub(crate) fn launch(&self, pair: Pair, stores: &[(Side, HeldImage)], ledger: &[u8], may_die: MayDie) -> Swept {
        let trace = Arc::new(CallTrace::default());
        let stacks = self.prepare(pair, stores, ledger, &trace);
        let host = VolumeHost::builder().runtime(self.runtime.handle().clone()).build();
        let engine = TestOperations::with(|builder| builder.volume_host(host.clone()));
        let tape = LogTape::default();
        let watch = (may_die == MayDie::Yes).then(|| {
            let sides = stacks
                .iter()
                .map(|(side, stack)| WatchedSide {
                    side: *side,
                    store: Arc::clone(&stack.store),
                    row: pair.personality(*side).backend().row(),
                })
                .collect();
            let events = Arc::clone(engine.events());
            let told = Box::new(move || notices(&events));
            let watch = Arc::new(CrashWatch::new(sides, tape.clone(), told, Keep::Every));
            watch.step_starts(0);
            trace.watch_with(Arc::clone(&watch) as _);
            engine.claim_onto(tape);
            watch
        });
        for (side, stack) in &stacks {
            let id = VolumeId::from_wire(id(*side));
            engine
                .volumes()
                .register(&id, Arc::clone(&stack.volume) as Arc<dyn Volume>);
        }
        let sweep = engine
            .claim_ledger(Some(&self.data_dir))
            .expect("a new engine's first claim");
        sweep.wait();
        Swept {
            after: self.runtime.block_on(snapshot(&stacks, &host)),
            notices: notices(engine.events()),
            recorded: engine.still_recorded(),
            states: watch.map(|watch| watch.step_ends().states).unwrap_or_default(),
        }
    }
}

fn id(side: Side) -> &'static str {
    match side {
        Side::A => SIDE_A_ID,
        Side::B => SIDE_B_ID,
    }
}

/// Fresh stacks holding `stores`. The drives and servers are what they were, faults they always have
/// included, and there: an app that starts connects anew.
fn stacks(pair: Pair, stores: &[(Side, HeldImage)], trace: &Arc<CallTrace>) -> Vec<(Side, SideStack)> {
    stores
        .iter()
        .map(|(side, image)| {
            let personality = pair.personality(*side).connected();
            let store = personality.store(id(*side)).holding(image);
            (*side, personality.stack(store, *side, trace))
        })
        .collect()
}

async fn snapshot(stacks: &[(Side, SideStack)], host: &VolumeHost) -> Snapshot {
    let mut snapshot = Snapshot::new();
    for (_, stack) in stacks {
        snapshot.add_store(&stack.store, host).await;
    }
    snapshot
}

/// What the person was told is kept under another name.
pub(crate) fn notices(events: &RecordingEngineEvents) -> Vec<KeptNotice> {
    let told = events.leftovers_kept.lock_ignore_poison();
    told.iter()
        .filter_map(|event| {
            let (name, kept_name) = match &event.kept {
                KeptLeftover::OriginalKept { name, kept_name }
                | KeptLeftover::NewerVersionKept { name, kept_name }
                | KeptLeftover::ReplacementUndone { name, kept_name } => (name, kept_name),
                KeptLeftover::UnfinishedLanding { file_name, kept_name } => (file_name, kept_name),
                _ => return None,
            };
            Some(KeptNotice {
                volume: event.volume_name.clone(),
                name: name.clone(),
                kept_name: kept_name.clone(),
            })
        })
        .collect()
}
