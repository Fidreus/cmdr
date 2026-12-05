//! The on-device server Cmdr manages, reached on demand: a backend that leases the server per
//! request (`on_demand::acquire`), which loads the model when it's unloaded, and points itself at
//! wherever the server listens now. `ai/DETAILS.md` § Idle unload and on-demand load.

use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

use futures_util::stream::{BoxStream, StreamExt};
use genai::adapter::AdapterKind;
use genai::resolver::{AuthData, Endpoint, ServiceTargetResolver};
use genai::{Client, ModelIden, ServiceTarget};

use super::{AiBackend, AiError, GENAI_BUILD_WITH_REQWEST, local_http_client};
use crate::ai::on_demand::{LeaseRefusal, LocalLease};

impl AiBackend {
    /// The on-device server Cmdr manages, wherever it listens. Every request first leases it
    /// (`on_demand::acquire`), which loads the model when it's unloaded and keeps it loaded until
    /// the request (or its stream) ends. What `manager::resolve_backend` hands out for `local`.
    pub(in crate::ai) fn local_on_demand() -> Self {
        let port = Arc::new(AtomicU16::new(0));
        let resolver = make_local_resolver(Arc::clone(&port));
        let client = Client::builder()
            .with_reqwest(local_http_client())
            .with_service_target_resolver(resolver)
            .build()
            .expect(GENAI_BUILD_WITH_REQWEST);
        Self {
            client,
            managed_local_port: Some(port),
            ..Self::local(0)
        }
    }

    /// Leases the managed local server for one request ([`AiBackend::local_on_demand`]),
    /// loading it first when needed, and points this backend at its port. `None` for any other
    /// backend. Hold the lease until the request (or its stream) ends.
    pub(super) async fn lease_local_server(&self) -> Result<Option<LocalLease>, AiError> {
        let Some(port) = &self.managed_local_port else {
            return Ok(None);
        };
        let (lease, current) = crate::ai::on_demand::acquire().await?;
        port.store(current, Ordering::Relaxed);
        Ok(Some(lease))
    }
}

impl From<LeaseRefusal> for AiError {
    fn from(refusal: LeaseRefusal) -> Self {
        match refusal {
            LeaseRefusal::Unavailable => Self::Unavailable,
            LeaseRefusal::Managed(refusal) => Self::Managed(refusal),
        }
    }
}

/// Keeps `lease` alive exactly as long as `stream`: a streaming reply holds the local model
/// loaded until the caller drops the stream, finished or cancelled.
pub(in crate::ai) fn held_while_streaming<T: Send + 'static>(
    stream: impl futures_util::Stream<Item = T> + Send + 'static,
    lease: Option<LocalLease>,
) -> BoxStream<'static, T> {
    match lease {
        None => stream.boxed(),
        Some(lease) => stream
            .map(move |item| {
                let _held = &lease;
                item
            })
            .boxed(),
    }
}

/// The resolver for [`AiBackend::local_on_demand`]: [`make_resolver`](super::make_resolver)'s local case, with the
/// endpoint read from `port` per request, since the server may listen elsewhere after a reload.
fn make_local_resolver(port: Arc<AtomicU16>) -> ServiceTargetResolver {
    ServiceTargetResolver::from_resolver_fn(move |_: ServiceTarget| -> genai::resolver::Result<ServiceTarget> {
        let port = port.load(Ordering::Relaxed);
        Ok(ServiceTarget {
            endpoint: Endpoint::from_owned(format!("http://127.0.0.1:{port}/v1/")),
            auth: AuthData::from_single(""),
            model: ModelIden::new(AdapterKind::OpenAI, "local-model"),
        })
    })
}
