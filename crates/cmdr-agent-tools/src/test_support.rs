//! What the crate's cells build a call from: a [`Host`] over an engine of the test's own,
//! or over none, and a [`CallCtx`].

use cmdr_operation_log::types::Initiator;
use cmdr_operations::testing::TestOperations;
use tokio_util::sync::CancellationToken;

use crate::{CallCtx, Host};

/// The budget a test host cuts results to: the app's ceiling at the time of writing, so a cell
/// reads like a real call.
pub(crate) const TEST_RESULT_TOKENS: usize = 8_000;

/// A host over a fresh engine of the test's own, and that engine, for a cell that parks an
/// operation on it. Call inside a tokio runtime: the host takes the current one.
pub(crate) fn host_with_engine() -> (Host, TestOperations) {
    let engine = TestOperations::new();
    let host = Host::builder(tokio::runtime::Handle::current(), TEST_RESULT_TOKENS)
        .engine((*engine).clone())
        .build();
    (host, engine)
}

/// A host whose app hasn't installed an engine yet.
pub(crate) fn host_without_engine() -> Host {
    Host::builder(tokio::runtime::Handle::current(), TEST_RESULT_TOKENS).build()
}

/// A person-started agent call with nothing agreed.
pub(crate) fn agent_call() -> CallCtx {
    CallCtx {
        initiator: Initiator::Agent,
        cancel: CancellationToken::new(),
        started: true,
        agreed: None,
    }
}

// ── The write cells' host ───────────────────────────────────────────────────

#[cfg(unix)]
use std::future::Future;
#[cfg(unix)]
use std::pin::Pin;
#[cfg(unix)]
use std::sync::Arc;

#[cfg(unix)]
use crate::host::{Tags, VolumeFactsSource};
#[cfg(unix)]
use crate::place::{IndexSources, VolumeFact, VolumeFacts, VolumeKind};

#[cfg(unix)]
/// Fixed volume facts, for a host that places paths without a registry.
struct FixedFacts(VolumeFacts);

#[cfg(unix)]
impl VolumeFactsSource for FixedFacts {
    fn now(&self) -> Pin<Box<dyn Future<Output = VolumeFacts> + Send + '_>> {
        let facts = self.0.clone();
        Box::pin(async move { facts })
    }
}

#[cfg(unix)]
/// A local volume's fact: connected or saved, rooted at `root`.
pub(crate) fn local_fact(id: &str, root: &str, live: bool) -> VolumeFact {
    VolumeFact {
        id: id.to_string(),
        name: id.to_string(),
        kind: VolumeKind::Local,
        root: root.to_string(),
        live,
        connection_state: None,
        earlier_roots: Vec::new(),
        index: IndexSources::none(id),
        share: None,
    }
}

#[cfg(unix)]
/// A host over `engine` that places paths on `volumes` (the first holding a bare path wins,
/// so list the boot disk first), with `tags` for a tag cell.
pub(crate) fn write_host(engine: &TestOperations, volumes: Vec<VolumeFact>, tags: Option<Arc<dyn Tags>>) -> Host {
    let mut builder = Host::builder(tokio::runtime::Handle::current(), TEST_RESULT_TOKENS)
        .engine((**engine).clone())
        .volume_facts(Arc::new(FixedFacts(VolumeFacts {
            volumes,
            mount_areas: vec!["/Volumes".to_string()],
        })));
    if let Some(tags) = tags {
        builder = builder.tags(tags);
    }
    builder.build()
}
