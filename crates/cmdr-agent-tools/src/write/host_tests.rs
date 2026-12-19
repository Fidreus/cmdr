//! The write cells' host: a [`Host`] over an engine of the test's own, placing paths on the volumes the
//! cell names, with the tag writer and the write-target gate of its choosing. Unix only: the cells
//! place real temp paths under `/`.
#![cfg(unix)] // POSIX paths: the cells place real temp paths under `/`

use crate::Host;
use crate::test_support::TEST_RESULT_TOKENS;
use cmdr_operations::testing::TestOperations;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::host::{ContentGate, Tags, VolumeFactsSource, WriteTargetRefusal};
use crate::place::{IndexSources, VolumeFact, VolumeFacts, VolumeKind};

/// Fixed volume facts, for a host that places paths without a registry.
struct FixedFacts(VolumeFacts);

impl VolumeFactsSource for FixedFacts {
    fn now(&self) -> Pin<Box<dyn Future<Output = VolumeFacts> + Send + '_>> {
        let facts = self.0.clone();
        Box::pin(async move { facts })
    }
}

/// A gate that lets every place through, for the cells that aren't about the gate.
struct Open;

impl ContentGate for Open {
    fn write_target<'a>(
        &'a self,
        _path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), WriteTargetRefusal>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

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

/// A host over `engine` that places paths on `volumes` (the first holding a bare path wins,
/// so list the boot disk first), with `tags` for a tag cell.
pub(crate) fn write_host(engine: &TestOperations, volumes: Vec<VolumeFact>, tags: Option<Arc<dyn Tags>>) -> Host {
    write_host_gated(engine, volumes, tags, Some(Arc::new(Open)))
}

/// [`write_host`] with the host's write-target gate of the cell's choosing (or none).
pub(crate) fn write_host_gated(
    engine: &TestOperations,
    volumes: Vec<VolumeFact>,
    tags: Option<Arc<dyn Tags>>,
    gate: Option<Arc<dyn ContentGate>>,
) -> Host {
    let mut builder = Host::builder(tokio::runtime::Handle::current(), TEST_RESULT_TOKENS)
        .engine((**engine).clone())
        .volume_facts(Arc::new(FixedFacts(VolumeFacts {
            volumes,
            mount_areas: vec!["/Volumes".to_string()],
        })));
    if let Some(tags) = tags {
        builder = builder.tags(tags);
    }
    if let Some(gate) = gate {
        builder = builder.content_gate(gate);
    }
    builder.build()
}
