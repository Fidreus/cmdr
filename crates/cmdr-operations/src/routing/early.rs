//! A copy's and a move's id, before the checks that read the whole selection (#1975).
//!
//! Every start reserves its id first (`../manager/preparing.rs`) and then takes the ordinary route
//! under it, so ❗ no check lives here twice or moved: the route asks everything it always asked.
//! There are two doors:
//!
//! - **The window's** ([`EarlyTransfer::begin_copy`], [`EarlyTransfer::begin_move`]) answers
//!   with the id at once. What it can ask without the whole list still refuses before the id. A later
//!   refusal is the operation's own ending: `write-error`, then `write-settled`. ❗ Only a view that
//!   shows the operation hears that, so a start with none asks for its answer after the checks
//!   ([`VolumeCopyConfig::answers_after_checks`]) and gets every refusal as the start's.
//! - **Everyone else's** ([`Operations::start_volume_copy`], [`Operations::start_volume_move`]: an
//!   agent, the shell, a Retry) waits for the checks, so a refusal comes back typed to whoever asked.
//!   The operation is on the list meanwhile, and a Cancel there ends it as it does the window's.

use std::sync::Arc;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::{RoutedKind, Volume, VolumeId};
use cmdr_operation_log::types::{Initiator, OperationId};

use super::{ExpectedSources, refuse_a_filter_here, source_cannot_give_up_its_files, source_volume_missing};
use crate::Operations;
use crate::event_sinks::OperationEventSink;
use crate::manager::{Footprint, OperationDescriptor, OperationItems, OperationSummaryText, Prepared, emit_settled};
use crate::summary::{ITEM_NAMES_SHOWN, volume_items_at};
use crate::types::{
    RollbackSupport, VolumeCopyConfig, WriteErrorEvent, WriteOperationError, WriteOperationPhase,
    WriteOperationStartResult, WriteOperationType, WriteProgressEvent,
};
use crate::wire_paths::text_without_trailing_separators;

/// Hears the id of an [`EarlyTransfer`] before anyone else does, and answers how to read the rest.
type WithItsId = Box<dyn FnOnce(&OperationId) -> ReadTransfer + Send>;

/// Reads the rest of an [`EarlyTransfer`], off the caller's path. Its refusal is the operation's. ❗ It's
/// dropped unasked when a panic ends the checks, so whatever it holds goes back by itself.
type ReadTransfer = Box<dyn FnOnce(VolumeCopyConfig) -> Result<WholeTransfer, WriteOperationError> + Send>;

/// Hears how the checks of an [`EarlyTransfer`] ended, once.
type OncePrepared = Box<dyn FnOnce(&OperationId, PreparedAs) + Send>;

/// What an [`EarlyTransfer`] left to read: every source, the config with whatever it takes the sources
/// to know, and what the caller owes the operation once its checks end.
type WholeTransfer = (Vec<AppPathBuf>, VolumeCopyConfig, OncePrepared);

/// How a start's checks ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreparedAs {
    /// The operation goes on: it waits or runs, or is over already.
    Started,
    /// A Cancel ended it, with nothing touched.
    Canceled,
    /// It was refused, with nothing touched.
    Refused,
}

/// A copy or move as the window hands it over: enough to give it an id, and how to read the rest.
pub struct EarlyTransfer {
    /// Where its events go.
    pub events: Arc<dyn OperationEventSink>,
    /// The volume its sources are on.
    pub source_volume_id: VolumeId,
    /// How many sources the person picked.
    pub item_count: usize,
    /// The first few of them ([`Self::SOURCES_AHEAD`]), for its row in the queue.
    pub first_sources: Vec<AppPathBuf>,
    /// The volume it lands on.
    pub dest_volume_id: VolumeId,
    /// The folder it lands in, as the dialog's box has it.
    pub dest_path: String,
    /// What the dialog chose.
    pub config: VolumeCopyConfig,
    /// Who started it.
    pub initiator: Initiator,
    /// Hears the id, and reads the rest. What the operation has to hold from its first moment on is
    /// taken here.
    pub with_id: WithItsId,
}

impl EarlyTransfer {
    /// How many sources a caller reads before it asks.
    pub const SOURCES_AHEAD: usize = ITEM_NAMES_SHOWN;

    /// Gives a copy its id and answers at once; the checks that read every source go on behind it.
    /// With [`VolumeCopyConfig::answers_after_checks`] it answers once they end.
    ///
    /// # Errors
    ///
    /// What it can tell without the whole list: a volume that's gone, a destination that isn't there,
    /// takes no writes, or can't be told. Every refusal, when it answers after the checks.
    pub async fn begin_copy(self, engine: &Operations) -> Result<WriteOperationStartResult, WriteOperationError> {
        engine.begin(Kind::Copy, self).await
    }

    /// Gives a move its id, as [`Self::begin_copy`] gives a copy one.
    ///
    /// # Errors
    ///
    /// A copy's, and a source that can't give up its files.
    pub async fn begin_move(self, engine: &Operations) -> Result<WriteOperationStartResult, WriteOperationError> {
        engine.begin(Kind::Move, self).await
    }
}

/// Which of the two it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Copy,
    Move,
}

impl Kind {
    fn operation_type(self) -> WriteOperationType {
        match self {
            Self::Copy => WriteOperationType::Copy,
            Self::Move => WriteOperationType::Move,
        }
    }
}

/// What a reservation shows of its operation until the real one replaces it.
struct Shown<'a> {
    operation_type: WriteOperationType,
    source: &'a Arc<dyn Volume>,
    destination: &'a Arc<dyn Volume>,
    items: OperationItems,
}

/// What a start's two ends and its first source say of it.
struct Asked {
    operation_type: WriteOperationType,
    source: Arc<dyn Volume>,
    destination: Arc<dyn Volume>,
    /// The folder it lands in.
    to: AppPathBuf,
}

/// Why nothing started, when the checks didn't say.
fn ended_without_a_word() -> WriteOperationError {
    WriteOperationError::IoError {
        path: String::new(),
        message: "The start ended without starting anything".into(),
    }
}

impl Prepared {
    /// What a caller who waited for the checks hears. One canceled had started: it ended as canceled.
    fn answer(self, refusal: Option<WriteOperationError>) -> Result<(), WriteOperationError> {
        match self {
            Self::HandedOver | Self::Canceled => Ok(()),
            Self::NotStarted => Err(refusal.unwrap_or_else(ended_without_a_word)),
        }
    }
}

/// A start whose id is reserved. ❗ However its checks end, a dropped caller or a panic included, the
/// reservation goes with them.
struct Reserved {
    /// Speaks for this one start: what the route spawns takes the reserved id.
    engine: Operations,
    operation_id: OperationId,
    operation_type: WriteOperationType,
    source_volume_id: VolumeId,
    /// Where a refusal is told, for a start whose caller has gone with its id.
    tells: Option<Arc<dyn OperationEventSink>>,
    ended: bool,
}

impl Reserved {
    /// The checks are over: `refusal` says why nothing started, when they said. Whether the operation
    /// goes on, or was canceled, which is an ending of its own.
    fn end(&mut self, refusal: Option<&WriteOperationError>) -> Prepared {
        self.ended = true;
        let manager = self.engine.manager();
        let prepared = manager.preparation_ended(&self.operation_id);
        if prepared != Prepared::NotStarted {
            return prepared;
        }
        let Some(events) = &self.tells else {
            manager.free_reserved(&self.operation_id);
            return prepared;
        };
        let error = refusal.cloned().unwrap_or_else(ended_without_a_word);
        // As an operation that runs ends: told while it's on the list, settled once it's off.
        events.emit_error(WriteErrorEvent::new(&self.operation_id, self.operation_type, error));
        manager.free_reserved(&self.operation_id);
        emit_settled(
            &**events,
            &self.operation_id,
            self.operation_type,
            self.source_volume_id.clone(),
        );
        prepared
    }

    fn started(&self) -> WriteOperationStartResult {
        WriteOperationStartResult {
            operation_id: self.operation_id.to_string(),
            operation_type: self.operation_type,
        }
    }
}

impl Drop for Reserved {
    fn drop(&mut self) {
        if !self.ended {
            self.end(None);
        }
    }
}

impl Operations {
    /// The id an operation this handle starts takes: the one its start reserved or claimed a rest for, once, or a
    /// new one.
    pub(crate) fn starting_id(&self) -> OperationId {
        match &self.starting {
            Some(reserved) if self.manager().is_reserved(reserved) => reserved.clone(),
            _ => cmdr_operation_log::new_operation_id(),
        }
    }

    /// This engine, for the one start whose operation is to have the id `starting`.
    pub(crate) fn speaking_for(&self, starting: OperationId) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            starting: Some(starting),
        }
    }

    /// Lets the preview of a start that was refused go: its dialog handed it over, so nobody else will.
    pub(super) fn let_preview_go(&self, preview_id: Option<&str>) {
        if let Some(preview_id) = preview_id {
            self.stores().previews().let_go(preview_id);
        }
    }

    /// Whether a Cancel ended the start this handle speaks for while it was still being checked.
    pub(super) fn start_was_canceled(&self) -> bool {
        let reserved = self.starting.as_ref();
        reserved.is_some_and(|id| self.manager().start_was_canceled(id))
    }

    /// Gives a start its id and puts it on the list.
    fn reserve(
        &self,
        operation_id: OperationId,
        shown: Shown<'_>,
        (events, tells): (Arc<dyn OperationEventSink>, bool),
        (source_volume_id, dest_volume_id): (&VolumeId, &VolumeId),
        preview_id: Option<String>,
    ) -> Reserved {
        let descriptor = OperationDescriptor {
            operation_id: operation_id.clone(),
            operation_type: shown.operation_type,
            lanes: Vec::new(),
            volume_ids: vec![source_volume_id.clone(), dest_volume_id.clone()],
            summary: OperationSummaryText {
                source: Some(shown.source.name().to_string()),
                destination: Some(shown.destination.name().to_string()),
                items: Some(shown.items),
            },
            // "Start now" on another operation asks what this one touches, which isn't read yet.
            footprint: Footprint::unknown(),
            // There's nothing to take back while it's being checked.
            rollback_support: RollbackSupport::Supported,
            preview_id,
            reverses: None,
        };
        self.manager()
            .reserve(descriptor, Arc::clone(&events), source_volume_id.clone());
        Reserved {
            engine: self.speaking_for(operation_id.clone()),
            operation_id,
            operation_type: shown.operation_type,
            source_volume_id: source_volume_id.clone(),
            tells: tells.then_some(events),
            ended: false,
        }
    }

    /// Starts a copy across volume types and waits for its checks, so a refusal comes back typed. Its
    /// row is on the list meanwhile. One canceled there answers as started: it ended as canceled.
    #[allow(
        clippy::too_many_arguments,
        reason = "the same request `route_volume_copy` takes, passed through whole"
    )]
    pub async fn start_volume_copy(
        &self,
        events: Arc<dyn OperationEventSink>,
        source_volume_id: VolumeId,
        source_paths: Vec<AppPathBuf>,
        dest_volume_id: VolumeId,
        dest_path: String,
        config: VolumeCopyConfig,
        initiator: Initiator,
        expected_sources: Option<ExpectedSources>,
    ) -> Result<WriteOperationStartResult, WriteOperationError> {
        self.start_and_wait(
            Kind::Copy,
            events,
            source_volume_id,
            source_paths,
            dest_volume_id,
            dest_path,
            config,
            initiator,
            expected_sources,
        )
        .await
    }

    /// Starts a move across volume types, as [`Self::start_volume_copy`] starts a copy.
    #[allow(
        clippy::too_many_arguments,
        reason = "the same request `route_volume_move` takes, passed through whole"
    )]
    pub async fn start_volume_move(
        &self,
        events: Arc<dyn OperationEventSink>,
        source_volume_id: VolumeId,
        source_paths: Vec<AppPathBuf>,
        dest_volume_id: VolumeId,
        dest_path: String,
        config: VolumeCopyConfig,
        initiator: Initiator,
        expected_sources: Option<ExpectedSources>,
    ) -> Result<WriteOperationStartResult, WriteOperationError> {
        self.start_and_wait(
            Kind::Move,
            events,
            source_volume_id,
            source_paths,
            dest_volume_id,
            dest_path,
            config,
            initiator,
            expected_sources,
        )
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "`start_volume_copy`'s request, and which one it is"
    )]
    async fn start_and_wait(
        &self,
        kind: Kind,
        events: Arc<dyn OperationEventSink>,
        source_volume_id: VolumeId,
        source_paths: Vec<AppPathBuf>,
        dest_volume_id: VolumeId,
        dest_path: String,
        config: VolumeCopyConfig,
        initiator: Initiator,
        expected_sources: Option<ExpectedSources>,
    ) -> Result<WriteOperationStartResult, WriteOperationError> {
        let volumes = self.host().volumes();
        let preview_id = config.preview_id.clone();
        // A rest's was picked at the press.
        let speaks = self.speaking_for(self.starting_id());
        // A volume that isn't there (yet) has no row to show; the route registers it, or refuses.
        let ends = volumes.get(&source_volume_id).zip(volumes.get(&dest_volume_id));
        let mut reserved = ends.and_then(|(source, destination)| {
            let mut items = volume_items_at(&*source, &source_paths, config.source_kinds, None);
            items.extracts = config.is_extract;
            let shown = Shown {
                operation_type: kind.operation_type(),
                items,
                source: &source,
                destination: &destination,
            };
            let ends = (&source_volume_id, &dest_volume_id);
            Some(self.reserve(
                speaks.starting.clone()?,
                shown,
                (Arc::clone(&events), false),
                ends,
                preview_id.clone(),
            ))
        });
        let engine = reserved.as_ref().map_or(&speaks, |reserved| &reserved.engine);
        let started = engine
            .prepare(
                kind,
                events,
                source_volume_id,
                source_paths,
                dest_volume_id,
                dest_path,
                config,
                initiator,
                expected_sources,
            )
            .await;
        let Some(reserved) = &mut reserved else {
            return started.inspect_err(|_| self.let_preview_go(preview_id.as_deref()));
        };
        if reserved.end(None) == Prepared::Canceled {
            return Ok(reserved.started());
        }
        started
    }

    /// The whole start, under whichever id this handle speaks for.
    #[allow(
        clippy::too_many_arguments,
        reason = "`start_volume_copy`'s request, and which one it is"
    )]
    async fn prepare(
        &self,
        kind: Kind,
        events: Arc<dyn OperationEventSink>,
        source_volume_id: VolumeId,
        source_paths: Vec<AppPathBuf>,
        dest_volume_id: VolumeId,
        dest_path: String,
        config: VolumeCopyConfig,
        initiator: Initiator,
        expected_sources: Option<ExpectedSources>,
    ) -> Result<WriteOperationStartResult, WriteOperationError> {
        // Boxed: each route's future is big, and a caller's holds this one by value.
        match kind {
            Kind::Copy => {
                Box::pin(self.prepare_volume_copy(
                    events,
                    source_volume_id,
                    source_paths,
                    dest_volume_id,
                    dest_path,
                    config,
                    initiator,
                    expected_sources,
                ))
                .await
            }
            Kind::Move => {
                Box::pin(self.prepare_volume_move(
                    events,
                    source_volume_id,
                    source_paths,
                    dest_volume_id,
                    dest_path,
                    config,
                    initiator,
                    expected_sources,
                ))
                .await
            }
        }
    }

    async fn begin(
        &self,
        kind: Kind,
        transfer: EarlyTransfer,
    ) -> Result<WriteOperationStartResult, WriteOperationError> {
        let EarlyTransfer {
            events,
            source_volume_id,
            item_count,
            first_sources,
            dest_volume_id,
            dest_path,
            config,
            initiator,
            with_id,
        } = transfer;
        let Asked {
            operation_type,
            source,
            destination,
            to,
        } = self
            .refused_before_the_id(
                kind,
                (&source_volume_id, &first_sources),
                (&dest_volume_id, &dest_path),
                &config,
            )
            .await
            .inspect_err(|_| self.let_preview_go(config.preview_id.as_deref()))?;
        let mut items = volume_items_at(
            &*source,
            &first_sources,
            config.source_kinds,
            Some((&*destination, &to)),
        );
        items.extracts = config.is_extract;
        // Its type says only that a zip changes.
        items.zip_edit = (operation_type == WriteOperationType::ArchiveEdit).then_some(kind.operation_type());
        if item_count > first_sources.len() {
            items.count = u32::try_from(item_count).unwrap_or(u32::MAX);
            items.kinds = config.source_kinds;
            // The rest may come from another folder.
            items.from = None;
        }
        let shown = Shown {
            operation_type,
            source: &source,
            destination: &destination,
            items,
        };
        let ends = (&source_volume_id, &dest_volume_id);
        let answers_after_checks = config.answers_after_checks;
        let tells = (Arc::clone(&events), !answers_after_checks);
        let id = cmdr_operation_log::new_operation_id();
        // ❗ Before the row is out: whoever sees it finds what it holds taken.
        let read = with_id(&id);
        let mut reserved = self.reserve(id, shown, tells, ends, config.preview_id.clone());
        let started = reserved.started();
        // ❗ After the list has the row: a view drops progress for an id it doesn't know.
        self.new_operation_state(std::time::Duration::from_millis(config.progress_interval_ms))
            .emit_progress_via_sink(
                &*events,
                WriteProgressEvent::new(
                    &reserved.operation_id,
                    operation_type,
                    WriteOperationPhase::Preparing,
                    None,
                    0,
                    item_count,
                    0,
                    0,
                ),
            );
        let checks = async move {
            let (source_paths, config, once_prepared) = match read(config) {
                Ok(whole) => whole,
                Err(refusal) => return reserved.end(Some(&refusal)).answer(Some(refusal)),
            };
            // Canceled while it read: nobody needs the checks.
            let refusal = if reserved.engine.start_was_canceled() {
                None
            } else {
                let started = reserved.engine.prepare(
                    kind,
                    events,
                    source_volume_id,
                    source_paths,
                    dest_volume_id,
                    dest_path,
                    config,
                    initiator,
                    None,
                );
                started.await.err()
            };
            let prepared = reserved.end(refusal.as_ref());
            once_prepared(
                &reserved.operation_id,
                match prepared {
                    Prepared::HandedOver => PreparedAs::Started,
                    Prepared::Canceled => PreparedAs::Canceled,
                    Prepared::NotStarted => PreparedAs::Refused,
                },
            );
            prepared.answer(refusal)
        };
        if answers_after_checks {
            // Boxed: a caller's future holds this one by value.
            Box::pin(checks).await?;
        } else {
            self.host().runtime().spawn(async move {
                // allowed-discarded-outcome: `Reserved` told the refusal as the operation's ending
                let _ = checks.await;
            });
        }
        Ok(started)
    }

    /// The questions that take no more than the two ends and the first source, for the dialog to answer
    /// on the spot. The route asks them again.
    async fn refused_before_the_id(
        &self,
        kind: Kind,
        (source_volume_id, first_sources): (&VolumeId, &[AppPathBuf]),
        (dest_volume_id, dest_path): (&VolumeId, &str),
        config: &VolumeCopyConfig,
    ) -> Result<Asked, WriteOperationError> {
        if kind == Kind::Move {
            refuse_a_filter_here(&config.only_files, "a move")?;
        }
        let root = self.transfer_root(source_volume_id, dest_volume_id).await;
        let first = first_sources.first().map(|source| root.place(source.clone()));
        let dest_path = self
            .serving_root(dest_volume_id)
            .await
            .place_text(dest_path.to_string());
        let Some((source, route)) = self.resolve_source_volume(source_volume_id, first.as_deref()).await else {
            return Err(source_volume_missing(self.host(), source_volume_id, first_sources).await);
        };
        if kind == Kind::Move && route.is_some_and(|route| !route.can_give_up_files()) {
            return Err(source_cannot_give_up_its_files(&source));
        }
        let destination = self
            .resolve_destination(dest_volume_id, text_without_trailing_separators(dest_path))
            .await?;
        let out_of_zip = kind == Kind::Move && route == Some(RoutedKind::Archive);
        let into_zip = !out_of_zip && destination.routed == Some(RoutedKind::Archive);
        let operation_type = match into_zip {
            true => WriteOperationType::ArchiveEdit,
            false => kind.operation_type(),
        };
        Ok(Asked {
            operation_type,
            source,
            destination: destination.volume,
            to: destination.path,
        })
    }
}
