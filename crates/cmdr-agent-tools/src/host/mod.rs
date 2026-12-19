//! What a host hands every handler: plain values as fields, and (as later tools need
//! them) one seam trait per file in this folder, each reporting facts. Built once by
//! [`HostBuilder`], like the write engine's `EngineHost`.
//!
//! **Adding a seam** (append-only, so parallel work never edits the same line): one
//! field at the end of [`Host`]'s seam block, one builder method at the end of `impl
//! HostBuilder`, one `mod` line at the end of this file's module list, and the trait in
//! its own new file. A seam the host didn't supply answers a typed "unavailable",
//! ❌ never a panic.

use std::sync::Arc;

use cmdr_fs::rt::Runtime;
use cmdr_operations::Operations;

/// The values and seams a host answers for the tools.
pub struct Host {
    engine: Option<Operations>,
    runtime: Runtime,
    max_result_tokens: usize,
    // ── Seams (append new ones at the end) ──
    volume_facts: Option<Arc<dyn VolumeFactsSource>>,
    disk_access: Option<Arc<dyn DiskAccess>>,
}

impl Host {
    /// A builder over the two values every host has: the runtime handlers spawn and wait
    /// on, and the most a tool result may cost the model, in estimated tokens.
    pub fn builder(runtime: Runtime, max_result_tokens: usize) -> HostBuilder {
        HostBuilder {
            host: Host {
                engine: None,
                runtime,
                max_result_tokens,
                volume_facts: None,
                disk_access: None,
            },
        }
    }

    /// The write engine, or `None` before the host installed one, where a job tool
    /// answers what an engine with nothing running would.
    pub fn engine(&self) -> Option<&Operations> {
        self.engine.as_ref()
    }

    /// The runtime a handler spawns and waits on. ❌ Never an ambient spawn.
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// The most one tool result may cost the model, in estimated tokens: what
    /// [`fit_to_result_budget`](crate::fit_to_result_budget) cuts a list to.
    pub fn max_result_tokens(&self) -> usize {
        self.max_result_tokens
    }

    /// Every volume the host knows right now, for [`resolve`](crate::place::resolve), or
    /// `None` when this host supplies no volume facts: nothing can be placed then.
    pub async fn volume_facts(&self) -> Option<crate::place::VolumeFacts> {
        match &self.volume_facts {
            Some(source) => Some(source.now().await),
            None => None,
        }
    }

    /// The Full Disk Access facts, or `None` when the host supplied none: the caller answers
    /// "unavailable" rather than touch a place it can't vouch for.
    pub fn disk_access(&self) -> Option<&dyn DiskAccess> {
        self.disk_access.as_deref()
    }
}

/// Builds a [`Host`]: from [`Host::builder`].
pub struct HostBuilder {
    host: Host,
}

impl HostBuilder {
    /// The write engine the job tools steer. Operations started through it show in the
    /// window's queue like a person's, through the engine's own sink factory.
    pub fn engine(mut self, engine: Operations) -> Self {
        self.host.engine = Some(engine);
        self
    }

    /// The finished host.
    pub fn build(self) -> Host {
        self.host
    }

    // ── Seams (append new ones at the end) ──

    /// The volume facts the resolver reads ([`VolumeFactsSource`]).
    pub fn volume_facts(mut self, source: Arc<dyn VolumeFactsSource>) -> Self {
        self.host.volume_facts = Some(source);
        self
    }

    /// The Full Disk Access facts a read asks before and after it touches a place.
    pub fn disk_access(mut self, disk_access: Arc<dyn DiskAccess>) -> Self {
        self.host.disk_access = Some(disk_access);
        self
    }
}

mod volume_facts;
pub use volume_facts::VolumeFactsSource;
mod disk_access;
pub use disk_access::{DiskAccess, DiskAccessFact};
