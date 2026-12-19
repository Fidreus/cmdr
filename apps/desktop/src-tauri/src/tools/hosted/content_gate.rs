//! The app's answer to the agent tools' `ContentGate` seam: the write-target rules in
//! `sensitive.rs` (credentials, Cmdr's own data, the autostart places, links followed), the same
//! ones the pane `mkdir` / `mkfile` ask (`actions/file_ops.rs`).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use cmdr_agent_tools::{ContentGate, WriteTargetRefusal};

use crate::tools::sensitive::{self, Protected, WriteStop};

/// How long the link-following resolve may take before the place counts as unchecked: a hung
/// mount fails closed.
const GATE_BUDGET: Duration = Duration::from_secs(2);

/// The app's write-target rules.
pub(super) struct AppContentGate;

impl ContentGate for AppContentGate {
    fn write_target<'a>(
        &'a self,
        path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), WriteTargetRefusal>> + Send + 'a>> {
        let path = path.to_string();
        Box::pin(async move {
            // The resolve blocks on the disk, so it runs off the async worker.
            match tauri::async_runtime::spawn_blocking(move || sensitive::write_target_gate_within(&path, GATE_BUDGET))
                .await
            {
                Ok(answer) => answer.map_err(refusal_of),
                Err(_) => Err(WriteTargetRefusal::Unchecked),
            }
        })
    }
}

/// A stop as the crate's fact.
pub(crate) fn refusal_of(stop: WriteStop) -> WriteTargetRefusal {
    match stop {
        WriteStop::Protected(Protected::Credentials | Protected::PrivateKey) => WriteTargetRefusal::Credentials,
        WriteStop::Protected(Protected::BrowserData) => WriteTargetRefusal::BrowserData,
        WriteStop::Protected(Protected::MessageStore) => WriteTargetRefusal::MessageStore,
        WriteStop::Protected(Protected::CmdrData) => WriteTargetRefusal::CmdrData,
        WriteStop::Autostart => WriteTargetRefusal::Autostart,
        WriteStop::Unchecked => WriteTargetRefusal::Unchecked,
    }
}
