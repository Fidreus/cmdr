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

mod about;
mod content_gate;
mod disk_access;
mod live_search;
mod log_reads;
mod settled_ops;
mod tags;
mod volume_facts;

pub use about::{About, AboutLookup};
pub use content_gate::{ContentGate, WriteTargetRefusal};
pub use disk_access::{DiskAccess, DiskAccessFact};
pub use live_search::{LiveSearch, LiveSearchError};
pub use log_reads::OperationLogReads;
pub use settled_ops::{SettledEnding, SettledOp, SettledOps};
pub use tags::{TagAction, TagChange, TagColor, TagSkip, TagSkipReason, Tags, TagsWritten};
pub use volume_facts::VolumeFactsSource;

/// The values and seams a host answers for the tools.
pub struct Host {
    engine: Option<Operations>,
    runtime: Runtime,
    max_result_tokens: usize,
    // ── Seams (append new ones at the end) ──
    volume_facts: Option<Arc<dyn VolumeFactsSource>>,
    disk_access: Option<Arc<dyn DiskAccess>>,
    log_reads: Option<Arc<dyn OperationLogReads>>,
    settled_ops: Option<Arc<dyn SettledOps>>,
    about: Option<Arc<dyn About>>,
    tags: Option<Arc<dyn Tags>>,
    live_search: Option<Arc<dyn LiveSearch>>,
    content_gate: Option<Arc<dyn ContentGate>>,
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
                log_reads: None,
                settled_ops: None,
                about: None,
                tags: None,
                live_search: None,
                content_gate: None,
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

    /// The operation log's journal, or `None` when this host didn't supply one.
    pub fn log_reads(&self) -> Option<&Arc<dyn OperationLogReads>> {
        self.log_reads.as_ref()
    }

    /// The record of settled operations and its change signal, or `None` when this host didn't
    /// supply one.
    pub fn settled_ops(&self) -> Option<&Arc<dyn SettledOps>> {
        self.settled_ops.as_ref()
    }

    /// The card lookup `about_item` reads, or `None` when this host didn't supply one.
    pub fn about(&self) -> Option<&Arc<dyn About>> {
        self.about.as_ref()
    }

    /// The tag writer `tag_items` calls, or `None` when this host has no Finder tags.
    pub fn tags(&self) -> Option<&Arc<dyn Tags>> {
        self.tags.as_ref()
    }

    /// The live search `search` runs, or `None` when this host didn't supply one.
    pub fn live_search(&self) -> Option<&Arc<dyn LiveSearch>> {
        self.live_search.as_ref()
    }

    /// The host's write-target rules, or `None` when this host supplied none: a write answers
    /// "unavailable" rather than land somewhere nobody vouched for.
    pub fn content_gate(&self) -> Option<&Arc<dyn ContentGate>> {
        self.content_gate.as_ref()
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

    /// The journal the job tools read history from.
    pub fn log_reads(mut self, log_reads: Arc<dyn OperationLogReads>) -> Self {
        self.host.log_reads = Some(log_reads);
        self
    }

    /// The record of settled operations `operation_status` reads, and waits on.
    pub fn settled_ops(mut self, settled_ops: Arc<dyn SettledOps>) -> Self {
        self.host.settled_ops = Some(settled_ops);
        self
    }

    /// The card lookup `about_item` reads ([`About`]).
    pub fn about(mut self, about: Arc<dyn About>) -> Self {
        self.host.about = Some(about);
        self
    }

    /// The tag writer `tag_items` calls ([`Tags`]).
    pub fn tags(mut self, tags: Arc<dyn Tags>) -> Self {
        self.host.tags = Some(tags);
        self
    }

    /// The live search the `search` tool runs.
    pub fn live_search(mut self, live_search: Arc<dyn LiveSearch>) -> Self {
        self.host.live_search = Some(live_search);
        self
    }

    /// The host's write-target rules ([`ContentGate`]).
    pub fn content_gate(mut self, content_gate: Arc<dyn ContentGate>) -> Self {
        self.host.content_gate = Some(content_gate);
        self
    }
}
