//! `list_dir`'s request, the options it reads off it, its refusal, and its answer: what a call
//! asks, and what comes back, as types (`docs/specs/typed-core-plan.md` § 1).

use cmdr_fs::pluralize::grouped;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ListDirResult;
use crate::place::LocationMissResult;
use crate::tool::WireRefusal;

/// Rows per page when the caller doesn't say. Comfortably under the result budget
/// for a normal folder, so the common call is one round trip.
pub(super) const DEFAULT_LIMIT: usize = 50;
/// The ceiling on `limit`. `fit_to_result_budget` is the real cut; this only stops
/// a caller from asking for a page nothing could carry.
pub(super) const MAX_LIMIT: usize = 1_000;

// What a listing is ordered by. `Size` is the disk-usage question; the other two are browsing
// orders. (Plain comments here: a doc comment on an enum would become its field's description on
// the wire.)
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SortBy {
    Name,
    Size,
    Modified,
}

impl SortBy {
    /// The wire token, so the result can echo the order it actually used.
    pub(super) fn token(self) -> &'static str {
        match self {
            SortBy::Name => "name",
            SortBy::Size => "size",
            SortBy::Modified => "modified",
        }
    }

    /// The order a caller means when they name this key but no direction:
    /// biggest and newest first, names A→Z.
    pub(super) fn default_order(self) -> Order {
        match self {
            SortBy::Name => Order::Asc,
            SortBy::Size | SortBy::Modified => Order::Desc,
        }
    }
}

// The direction of the order.
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Order {
    Asc,
    Desc,
}

// Which children to keep. Absent means both.
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TypeFilter {
    #[serde(rename = "file")]
    Files,
    #[serde(rename = "dir")]
    Dirs,
}

/// `list_dir`'s request.
#[derive(Deserialize, JsonSchema, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ListDirRequest {
    /// Absolute or ~-relative folder to list. Relay the coverage block and any lower-bound size rather than a total the index can't back.
    pub(crate) path: String,
    /// From list_volumes or a result's location; omit for a path on a connected volume.
    pub(crate) volume_id: Option<String>,
    /// size ranks files and folders together by space used (a folder by its recursive total). Default name.
    pub(crate) sort_by: Option<SortBy>,
    /// Default desc for size and modified, asc for name.
    pub(crate) order: Option<Order>,
    /// Default 50, max 1000; a page may come back shorter to fit one result.
    pub(crate) limit: Option<u64>,
    /// Children to skip; resume with offset + returned.
    pub(crate) offset: Option<u64>,
    /// Only files or only folders; omit for both.
    #[serde(rename = "type")]
    pub(crate) type_filter: Option<TypeFilter>,
    /// true adds exact bytes and timestamps to rounded sizes and dates.
    #[expect(
        dead_code,
        reason = "every answer holds both; it tells the in-app model's compact rows which to keep"
    )]
    pub(crate) exact: Option<bool>,
}

/// The most entries a live read keeps. A hostile folder (200,000 build
/// artifacts) must not become a 200,000-row sort for a page of 50. It lives here, beside the
/// refusal that names it, so `request` never depends on `live` (which depends on `request`).
pub(crate) const LIVE_ENTRY_CAP: usize = 10_000;

/// What `list_dir` refuses.
#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(tag = "refusal", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum ListDirRefusal {
    /// A live read keeps only its first entries, so a page past them would be a page of nothing.
    OffsetPastLiveCap {
        /// The `offset` asked for.
        offset: usize,
        /// How many entries a live read keeps.
        cap: usize,
    },
}

impl WireRefusal for ListDirRefusal {
    fn message(&self) -> String {
        match self {
            Self::OffsetPastLiveCap { offset, cap } => format!(
                "This folder is read live, which keeps its first {} entries, so offset {offset} is past them. List a subfolder, or search it with a name pattern.",
                grouped(*cap as u64)
            ),
        }
    }

    fn every_variant() -> Vec<Self> {
        vec![Self::OffsetPastLiveCap {
            offset: LIVE_ENTRY_CAP,
            cap: LIVE_ENTRY_CAP,
        }]
    }
}

/// What a listing found: a page of one folder's children, or the typed miss the place or the read
/// answered instead. A miss is an answer.
#[derive(Debug)]
pub(crate) enum Reading {
    /// The folder's page (boxed: it dwarfs a miss).
    Listed(Box<ListDirResult>),
    /// Nothing to list there, and why.
    Missed(LocationMissResult),
}

/// `list_dir`'s answer: what was read, and the volume asked when a sibling of its share answered
/// in its place (`via`).
#[derive(Debug)]
pub(crate) struct ListDirAnswer {
    pub(super) reading: Reading,
    pub(super) via: Option<String>,
}

impl ListDirAnswer {
    pub(super) fn of(reading: Reading) -> Self {
        Self { reading, via: None }
    }
}

/// A parsed, defaulted `list_dir` request. Parsing is separate from listing so the
/// defaults and the clamps are testable without an index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ListOptions {
    pub sort_by: SortBy,
    pub order: Order,
    pub limit: usize,
    pub offset: usize,
    pub type_filter: Option<TypeFilter>,
}

impl Default for ListOptions {
    fn default() -> Self {
        Self {
            sort_by: SortBy::Name,
            order: SortBy::Name.default_order(),
            limit: DEFAULT_LIMIT,
            offset: 0,
            type_filter: None,
        }
    }
}

impl ListOptions {
    /// The paging and ordering a request asks for, defaulted and clamped. A `limit` clamps
    /// (decoded wide, so a narrow type wouldn't refuse it); an unknown token never gets here: it's
    /// a decode failure, because a caller who asked to rank by size and got name order would read
    /// the top row as the biggest one.
    pub(super) fn of(request: &ListDirRequest) -> Self {
        let sort_by = request.sort_by.unwrap_or(SortBy::Name);
        Self {
            sort_by,
            order: request.order.unwrap_or_else(|| sort_by.default_order()),
            limit: request.limit.map_or(DEFAULT_LIMIT, |n| {
                usize::try_from(n).map_or(MAX_LIMIT, |n| n.clamp(1, MAX_LIMIT))
            }),
            offset: request.offset.map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX)),
            type_filter: request.type_filter,
        }
    }
}
