//! `operations_list` and `operations_get`: read the durable journal, filtered and paged.
//!
//! Pure reads over a short-lived read-only connection the host opens
//! ([`OperationLogReads`](crate::OperationLogReads)): the journal's writer thread owns the one
//! write connection, and reads never contend with it under WAL. No journal yet answers "no
//! history", ❌ never a refusal.
//!
//! Every classification param (`kind`, `initiator`, `executionStatus`, `rollbackState`) and every
//! field of the results crosses the wire as the typed `cmdr_operation_log::types` enums in their
//! camelCase serde form, never a hand-parsed string: input tokens match the output the results
//! already serialize.
//!
//! ❗ The answers are pinned byte for byte by the app's golden cells
//! (`tools/tests/operation_log_golden_tests.rs`), key order included.

use cmdr_operation_log::query::{self, NameFilter, NameMatch, OperationSearchFilters};
use cmdr_operation_log::store::{OperationLogStoreError, OperationRow};
use cmdr_operation_log::types::{ExecutionStatus, Initiator, OpKind, RollbackState};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::budget::fit_to_result_budget;
use crate::ctx::{CallCtx, ToolAnswer};
use crate::host::Host;
use crate::json::{self, wire};
use crate::tool::{Failure, NoRefusal, Tool, WireRefusal};

/// Default op page for `operations_list`.
const DEFAULT_LIST_LIMIT: u32 = 50;
/// Default item page for `operations_get`.
const DEFAULT_ITEM_LIMIT: u32 = 200;
/// Upper bound on any page size, so a huge `limit` can't materialize an unbounded result off one
/// call.
const MAX_LIMIT: u32 = 1000;

// How `operations_list` matches `name`. (Plain comments here: a doc comment on an enum would
// become its field's description on the wire.)
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub(crate) enum NameMatchToken {
    Exact,
    Prefix,
}

// `operations_list`'s `kind` filter: the tool's own tokens, never the engine's enum.
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub(crate) enum KindFilter {
    Copy,
    Move,
    Delete,
    Trash,
    Rename,
    CreateFolder,
    CreateFile,
    ArchiveEdit,
}

impl KindFilter {
    fn engine(self) -> OpKind {
        match self {
            Self::Copy => OpKind::Copy,
            Self::Move => OpKind::Move,
            Self::Delete => OpKind::Delete,
            Self::Trash => OpKind::Trash,
            Self::Rename => OpKind::Rename,
            Self::CreateFolder => OpKind::CreateFolder,
            Self::CreateFile => OpKind::CreateFile,
            Self::ArchiveEdit => OpKind::ArchiveEdit,
        }
    }
}

// `operations_list`'s `initiator` filter.
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub(crate) enum InitiatorFilter {
    User,
    AiClient,
    Agent,
}

impl InitiatorFilter {
    fn engine(self) -> Initiator {
        match self {
            Self::User => Initiator::User,
            Self::AiClient => Initiator::AiClient,
            Self::Agent => Initiator::Agent,
        }
    }
}

// `operations_list`'s `executionStatus` filter.
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ExecutionStatusFilter {
    Queued,
    Running,
    Done,
    Failed,
    Canceled,
}

impl ExecutionStatusFilter {
    fn engine(self) -> ExecutionStatus {
        match self {
            Self::Queued => ExecutionStatus::Queued,
            Self::Running => ExecutionStatus::Running,
            Self::Done => ExecutionStatus::Done,
            Self::Failed => ExecutionStatus::Failed,
            Self::Canceled => ExecutionStatus::Canceled,
        }
    }
}

// `operations_list`'s `rollbackState` filter.
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub(crate) enum RollbackStateFilter {
    NotRollbackable,
    Rollbackable,
    RollingBack,
    RolledBack,
    PartiallyRolledBack,
}

impl RollbackStateFilter {
    fn engine(self) -> RollbackState {
        match self {
            Self::NotRollbackable => RollbackState::NotRollbackable,
            Self::Rollbackable => RollbackState::Rollbackable,
            Self::RollingBack => RollbackState::RollingBack,
            Self::RolledBack => RollbackState::RolledBack,
            Self::PartiallyRolledBack => RollbackState::PartiallyRolledBack,
        }
    }
}

/// `operations_list`'s request.
#[derive(Deserialize, JsonSchema, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OperationsListRequest {
    /// Start time at or after this (Unix ms).
    pub(crate) since: Option<i64>,
    /// Start time at or before this (Unix ms).
    pub(crate) until: Option<i64>,
    /// Item name to match (case- and Unicode-folded), exact or prefix per nameMatch; not a
    /// substring search.
    pub(crate) name: Option<String>,
    /// Default prefix.
    pub(crate) name_match: Option<NameMatchToken>,
    pub(crate) kind: Option<KindFilter>,
    pub(crate) initiator: Option<InitiatorFilter>,
    pub(crate) execution_status: Option<ExecutionStatusFilter>,
    pub(crate) rollback_state: Option<RollbackStateFilter>,
    /// Default 50, max 1000; a page may come back shorter, with returned, total, and truncated;
    /// use offset for the rest.
    pub(crate) limit: Option<u64>,
    /// Operations to skip.
    pub(crate) offset: Option<u64>,
}

/// `operations_get`'s request.
#[derive(Deserialize, JsonSchema, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OperationsGetRequest {
    /// The operation's id, as given by operations_list, a copy/move/delete response,
    /// cmdr://state operations, or the queue tool.
    pub(crate) operation_id: String,
    /// Default 200, max 1000; a page may come back shorter, with returned, total, and truncated;
    /// use offset for the rest.
    pub(crate) limit: Option<u64>,
    /// Item rows to skip.
    pub(crate) offset: Option<u64>,
}

/// What `operations_get` refuses.
#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(tag = "refusal", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum LogRefusal {
    /// No journal row with this id.
    UnknownOperation { operation_id: String },
}

impl WireRefusal for LogRefusal {
    fn message(&self) -> String {
        match self {
            Self::UnknownOperation { operation_id } => format!("No operation found with id {operation_id}"),
        }
    }

    fn every_variant() -> Vec<Self> {
        vec![Self::UnknownOperation {
            operation_id: "op-1".to_string(),
        }]
    }
}

/// The `operations_list` tool: operations from the journal, filtered and paged, newest first.
///
/// A bare (unfiltered) call reads the recent-operations feed (ordered by start time, so a
/// still-running op sorts first); any filter routes through the search query (ordered by end
/// time).
pub(crate) struct OperationsListTool;

impl Tool for OperationsListTool {
    type Request = OperationsListRequest;
    type Answer = Vec<OperationRow>;
    type Refusal = NoRefusal;

    async fn run(
        host: &Host,
        _call: &CallCtx,
        request: OperationsListRequest,
    ) -> Result<Vec<OperationRow>, Failure<NoRefusal>> {
        let (filters, limit, offset) = list_filters(&request);
        let use_recent = filters_are_empty(&filters);
        read_journal(host, Vec::new(), move |conn| {
            if use_recent {
                query::recent_operations(conn, limit, offset)
            } else {
                query::search_operations(conn, &filters, limit, offset)
            }
        })
        .await
    }

    fn shape(rows: Vec<OperationRow>, budget: usize) -> Value {
        let rows: Vec<Value> = rows.iter().map(operation_as_a_tool_says_it).collect();
        // Cut the page to what one tool result may carry (a 1000-row journal page dwarfs an agent's
        // prompt budget) and report both numbers, so the caller can page with `offset` instead of
        // losing rows silently.
        let fitted = fit_to_result_budget(rows, budget);
        let (total, returned, truncated) = (fitted.total, fitted.items.len(), fitted.truncated);
        json!({
            "operations": fitted.items,
            "count": returned,
            "total": total,
            "returned": returned,
            "truncated": truncated,
        })
    }

    fn legacy_sentence(field: &str, _params: &Value) -> String {
        match field {
            "nameMatch" => "nameMatch must be 'exact' or 'prefix'".to_string(),
            "limit" | "offset" => format!("'{field}' must be a non-negative integer"),
            "since" | "until" => format!("'{field}' must be an integer"),
            "name" => "'name' must be a string".to_string(),
            _ => format!("Invalid value for '{field}'"),
        }
    }
}

/// The `operations_get` tool: one operation's header plus a page of its item rows (full paths,
/// per-item outcome). Its `rollbackState` is what a caller watches a rollback settle by.
pub(crate) struct OperationsGetTool;

impl Tool for OperationsGetTool {
    type Request = OperationsGetRequest;
    type Answer = query::OperationDetail;
    type Refusal = LogRefusal;

    async fn run(
        host: &Host,
        _call: &CallCtx,
        request: OperationsGetRequest,
    ) -> Result<query::OperationDetail, Failure<LogRefusal>> {
        if request.operation_id.is_empty() {
            return Err(Failure::InvalidParam {
                field: "operationId",
                takes: Some("an operation id"),
            });
        }
        let limit = page_limit(request.limit, DEFAULT_ITEM_LIMIT);
        let offset = page_offset(request.offset);
        let op_id = request.operation_id.clone();
        let detail = read_journal(host, None, move |conn| {
            query::get_operation(conn, &op_id, limit, offset)
        })
        .await?;
        detail.ok_or(Failure::Tool(LogRefusal::UnknownOperation {
            operation_id: request.operation_id,
        }))
    }

    fn shape(mut detail: query::OperationDetail, budget: usize) -> Value {
        // Item rows carry full source and destination paths, so a 200-item page can outgrow
        // one tool result. Cut by size and report it; `totalItems` stays the honest
        // denominator and `offset` fetches the rest.
        let total = detail.total_items as usize;
        let fitted = fit_to_result_budget(std::mem::take(&mut detail.items), budget);
        let returned = fitted.items.len();
        detail.items = fitted.items;
        let mut value = wire(&detail);
        value["operation"] = operation_as_a_tool_says_it(&detail.operation);
        value["total"] = total.into();
        value["returned"] = returned.into();
        value["truncated"] = (returned < total).into();
        value
    }

    fn legacy_sentence(field: &str, _params: &Value) -> String {
        match field {
            "limit" | "offset" => format!("'{field}' must be a non-negative integer"),
            _ => "Missing 'operationId' parameter".to_string(),
        }
    }
}

/// The `operations_list` tool's handler.
pub async fn operations_list(host: &Host, ctx: &CallCtx, params: &Value) -> ToolAnswer {
    json::run::<OperationsListTool>(host, ctx, params).await
}

/// The `operations_get` tool's handler.
pub async fn operations_get(host: &Host, ctx: &CallCtx, params: &Value) -> ToolAnswer {
    json::run::<OperationsGetTool>(host, ctx, params).await
}

/// One journal row as the job tools answer it, for `operation_status`'s outcome.
pub(crate) async fn journaled_operation<R: Send + 'static>(
    host: &Host,
    op_id: &str,
) -> Result<Option<OperationRow>, Failure<R>> {
    let id = op_id.to_string();
    read_journal(host, None, move |conn| {
        cmdr_operation_log::store::read_operation(conn, &id)
    })
    .await
}

/// An operation as a tool answers it: `operationId`, the name `operations_get` and
/// `operations_rollback` take, since models handed `opId` guessed wrong. The journal's own row
/// keeps `opId`, which the operation log dialog reads over IPC.
///
/// ❗ Under `preserve_order` (the app's build) `Map::remove` swap-removes, so the row's last
/// field (`devSummary`) takes `opId`'s slot. The goldens pin that order.
fn operation_as_a_tool_says_it(row: &OperationRow) -> Value {
    let mut value = wire(row);
    if let Some(fields) = value.as_object_mut()
        && let Some(id) = fields.remove("opId")
    {
        fields.insert("operationId".to_string(), id);
    }
    value
}

/// `operations_list`'s filters and paging in the query API's shape.
fn list_filters(request: &OperationsListRequest) -> (OperationSearchFilters, u32, u32) {
    let filters = OperationSearchFilters {
        since: request.since,
        until: request.until,
        name: name_filter(request),
        // The tool exposes a single `kind`; the query takes a set (empty means any).
        kinds: request.kind.map(KindFilter::engine).into_iter().collect(),
        initiator: request.initiator.map(InitiatorFilter::engine),
        execution_status: request.execution_status.map(ExecutionStatusFilter::engine),
        rollback_state: request.rollback_state.map(RollbackStateFilter::engine),
    };
    (
        filters,
        page_limit(request.limit, DEFAULT_LIST_LIMIT),
        page_offset(request.offset),
    )
}

/// Whether no filter is set: the bare-list case that reads the recent feed.
fn filters_are_empty(f: &OperationSearchFilters) -> bool {
    f.since.is_none()
        && f.until.is_none()
        && f.name.is_none()
        && f.kinds.is_empty()
        && f.initiator.is_none()
        && f.execution_status.is_none()
        && f.rollback_state.is_none()
}

/// A `name` filter, defaulting to prefix match. The name is an exact or prefix match on the
/// folded item name (index-served), NOT a substring search: the schema says so, since a
/// `contains` scan isn't index-backed.
fn name_filter(request: &OperationsListRequest) -> Option<NameFilter> {
    let text = request.name.as_deref().filter(|text| !text.is_empty())?;
    let match_kind = match request.name_match {
        None | Some(NameMatchToken::Prefix) => NameMatch::Prefix,
        Some(NameMatchToken::Exact) => NameMatch::Exact,
    };
    Some(NameFilter {
        text: text.to_string(),
        match_kind,
    })
}

/// A page limit, clamped to [`MAX_LIMIT`] (a clamp stays a clamp: a narrow type would start
/// refusing); absent means `default`.
fn page_limit(limit: Option<u64>, default: u32) -> u32 {
    limit.map_or(default, |n| n.min(MAX_LIMIT as u64) as u32)
}

/// A paging offset; absent means 0.
fn page_offset(offset: Option<u64>) -> u32 {
    offset.map_or(0, |n| n.min(u32::MAX as u64) as u32)
}

/// Run `read` on a fresh read-only journal connection, on the host runtime's blocking pool. No
/// journal yet yields `empty`, so a tool degrades to "no history" rather than refusing.
pub(crate) async fn read_journal<R, T, F>(host: &Host, empty: T, read: F) -> Result<T, Failure<R>>
where
    R: Send + 'static,
    T: Send + 'static,
    F: FnOnce(&rusqlite::Connection) -> Result<T, OperationLogStoreError> + Send + 'static,
{
    let journal = std::sync::Arc::clone(host.log_reads().ok_or(Failure::Unavailable("operationLog"))?);
    host.runtime()
        .spawn_blocking(move || {
            let Some(conn) = journal.open_read().map_err(Failure::internal)? else {
                return Ok(empty);
            };
            read(&conn).map_err(|e| Failure::internal(e.to_string()))
        })
        .await
        .map_err(|e| Failure::internal(e.to_string()))?
}

#[cfg(test)]
mod tests;
