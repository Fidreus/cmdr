//! `extract_archive`: the entries of an archive (or of a folder inside one) land in a folder, by
//! path, with no pane or dialog.
//!
//! **An extract is a copy whose sources are the archive's top-level entries.** The tool lists them
//! (`list_directory_as_source`, the engine's own source listing), refuses what no agent can do (an
//! encrypted entry has no password path; an archive past the limits), and hands the rest to the
//! transfer layer (`transfer.rs`) as an ordinary copy: every landing runs the sensitive gate, the
//! person's scoped yes, and the engine's per-entry leave-out, exactly like `copy_items`. Nothing
//! here decides what's safe to land, so no archive can talk its way around the gate:
//!
//! - **A hostile name never reaches the engine**: the archive reader's sanitizer drops `../`
//!   members and over-deep names (`ArchiveIndex::quarantined`, counted in the answer), and an
//!   absolute name reads as relative, so it lands INSIDE the destination.
//! - **A top-level name is gated at its landing** (`.ssh` into `~` refuses `writeProtected`); a
//!   deeper one is judged by the engine where it lands, left out and counted (`leftOut`).
//! - **A link member is never followed**: the engine lands a link it can't keep as a link nowhere
//!   (`leftOut`, reason `link`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use cmdr_archive::{ArchiveIndex, ArchiveVolume};
use cmdr_fs::app_path::PathArithmetic;
use cmdr_fs::volume::{RoutedKind, VolumeError};

use super::place::{PlacedMiss, Side, app_path, place, volume_facts, volume_id_of};
use super::transfer::{OnConflict, Planned, TransferKind, TransferRequest, plan_up_to, start_up_to};
use super::transfer_answer::{TransferAnswer, shape as shape_transfer};
use super::transfer_refusal::{SourceState, TransferRefusal};
use crate::ctx::{CallCtx, ToolAnswer, ToolFailure, WriteIntent};
use crate::host::Host;
use crate::json::{decode_request, failure_for};
use crate::path_fields::{WriteSourceText, WriteTargetText};
use crate::place::LocationInput;
use crate::tool::{Failure, Tool, WireRefusal};

/// What one extract may hold. An agent past these asks the person to extract in Cmdr.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    /// Entries directly inside the place named (each is a source: gated, fingerprinted, listed
    /// in the question).
    pub(super) top_level: usize,
    /// Entries under it, folders included, the nesting a bomb hides in.
    pub(super) entries: usize,
    /// Uncompressed bytes under it, as the archive declares them.
    pub(super) bytes: u64,
}

/// The limits an agent's extract runs under.
pub(super) const LIMITS: Limits = Limits {
    top_level: 1_000,
    entries: 200_000,
    bytes: 100 * 1024 * 1024 * 1024,
};

/// An extract's request: an archive (or a folder inside one) and the folder its entries land in.
#[derive(Deserialize, JsonSchema, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ExtractRequest {
    /// The archive (zip, tar, 7z, and the like) or a folder inside one: an absolute or ~-relative
    /// path, like `~/Downloads/photos.zip` or `~/Downloads/photos.zip/2026`.
    pub(crate) path: WriteSourceText,
    /// From list_volumes or a result's location; omit for a path on a connected volume.
    pub(crate) volume_id: Option<String>,
    /// The folder the entries land in: an absolute or ~-relative path.
    pub(crate) destination: WriteTargetText,
    /// The destination's volume, when it isn't the archive's own.
    pub(crate) destination_volume_id: Option<String>,
    /// What a name already taken in the destination gets. Default skip.
    pub(crate) on_conflict: Option<OnConflict>,
    /// true answers what would happen (where each entry lands, what undo could reverse, any
    /// protected ground a person would be asked about) and starts nothing.
    pub(crate) dry_run: Option<bool>,
}

/// What only an extract refuses.
#[derive(Serialize, Debug)]
#[serde(tag = "refusal", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum ExtractOnly {
    /// The path isn't an archive Cmdr opens, or a folder inside one.
    NotAnArchive { path: String },
    /// The path is a file inside an archive. Extract its folder, or copy the file out.
    NotAFolder { path: String },
    /// An entry (or the archive's own header) is password protected, and no agent supplies a
    /// password.
    Encrypted { path: String },
    /// The archive is damaged, in a format Cmdr can't read, or too large to open.
    ArchiveUnreadable { path: String },
    /// Nothing sits there to extract (an empty archive, or one whose every name was rejected).
    EmptyArchive { path: String },
    /// More entries than one agent extract takes. `entries` is what was found (counting stops at
    /// the limit), `most` what an extract takes.
    TooManyEntries { path: String, entries: usize, most: usize },
    /// More bytes than one agent extract takes, as the archive declares them.
    TooLarge { path: String, most_bytes: u64 },
}

/// What an extract refuses: its own, or the transfer layer's (the gate, the held destination, the
/// engine's), whose tokens mean what they mean for a copy.
#[derive(Serialize, Debug)]
#[serde(untagged)]
pub(crate) enum ExtractRefusal {
    Extract(ExtractOnly),
    Transfer(TransferRefusal),
}

impl WireRefusal for ExtractRefusal {
    fn message(&self) -> String {
        match self {
            Self::Transfer(refusal) => refusal.message(),
            Self::Extract(ExtractOnly::NotAnArchive { path }) => format!(
                "{path} isn't an archive Cmdr can open, or a folder inside one, so nothing happened. To copy plain files, use copy_items."
            ),
            Self::Extract(ExtractOnly::NotAFolder { path }) => format!(
                "{path} is a file inside an archive, not a folder, so nothing happened. Extract its folder, or copy the file out with copy_items."
            ),
            Self::Extract(ExtractOnly::Encrypted { path }) => format!(
                "Entries in {path} are password protected, and no agent can give a password, so nothing happened. Tell the user to extract it in Cmdr."
            ),
            Self::Extract(ExtractOnly::ArchiveUnreadable { path }) => format!(
                "Cmdr couldn't read {path} as an archive (it may be damaged, in an unsupported format, or too large), so nothing happened."
            ),
            Self::Extract(ExtractOnly::EmptyArchive { path }) => {
                format!("There is nothing to extract in {path}, so nothing happened.")
            }
            Self::Extract(ExtractOnly::TooManyEntries { path, most, .. }) => format!(
                "{path}: it holds more than {most} entries, more than one agent extract takes, so nothing happened. Extract a folder inside it, or tell the user to extract it in Cmdr."
            ), // allowed-pluralize-noun: a limit, never one
            Self::Extract(ExtractOnly::TooLarge { path, .. }) => format!(
                "{path}: it declares more bytes than one agent extract takes, so nothing happened. Extract a folder inside it, or tell the user to extract it in Cmdr."
            ),
        }
    }

    fn every_variant() -> Vec<Self> {
        let path = String::new;
        let mut all = vec![
            Self::Extract(ExtractOnly::NotAnArchive { path: path() }),
            Self::Extract(ExtractOnly::NotAFolder { path: path() }),
            Self::Extract(ExtractOnly::Encrypted { path: path() }),
            Self::Extract(ExtractOnly::ArchiveUnreadable { path: path() }),
            Self::Extract(ExtractOnly::EmptyArchive { path: path() }),
            Self::Extract(ExtractOnly::TooManyEntries {
                path: path(),
                entries: 0,
                most: 0,
            }),
            Self::Extract(ExtractOnly::TooLarge {
                path: path(),
                most_bytes: 0,
            }),
        ];
        all.extend(TransferRefusal::every_variant().into_iter().map(Self::Transfer));
        all
    }
}

/// A transfer's failure as an extract's.
fn lift(failure: Failure<TransferRefusal>) -> Failure<ExtractRefusal> {
    match failure {
        Failure::Tool(refusal) => Failure::Tool(ExtractRefusal::Transfer(refusal)),
        Failure::InvalidParam { field, takes } => Failure::InvalidParam { field, takes },
        Failure::Unavailable(seam) => Failure::Unavailable(seam),
        Failure::Internal(message) => Failure::Internal(message),
    }
}

fn refuse<T>(only: ExtractOnly) -> Result<T, Failure<ExtractRefusal>> {
    Err(Failure::Tool(ExtractRefusal::Extract(only)))
}

/// What listing an archive found: the copy that extracts it, or a place that can't be placed.
pub(super) enum Listed {
    /// The extract as a copy of the entries, and how many names the archive's reader rejected.
    Ready {
        request: Box<TransferRequest>,
        rejected: usize,
    },
    /// An end couldn't be placed: an answer, not a failure.
    Miss(Box<PlacedMiss>),
}

/// Read the archive and build the copy: place the archive and the destination, open it, refuse
/// what an agent can't extract, and name every top-level entry as a source.
pub(super) async fn list(
    host: &Host,
    request: &ExtractRequest,
    limits: Limits,
) -> Result<Listed, Failure<ExtractRefusal>> {
    let engine = host.engine().ok_or(Failure::Unavailable("engine"))?;
    let facts = volume_facts(host).await?;
    let located = match place(
        &facts,
        &LocationInput {
            volume_id: volume_id_of(request.volume_id.clone()),
            path: request.path.0.clone(),
        },
        Side::Source,
    ) {
        Ok(placed) => placed.location,
        Err(miss) => return Ok(Listed::Miss(miss)),
    };
    let shown = located.path.clone();
    let at = app_path::<ExtractRefusal>(&shown, "path")?;

    // A path inside an archive routes to its volume whether or not the entry exists, so a probe one
    // name below `at` finds the archive serving `at` (the archive's own path reads as a file to
    // the engine's lexical gate), and a plain folder named `x.zip` routes nowhere.
    let probe = app_path::<ExtractRefusal>(&format!("{}/x", shown.trim_end_matches('/')), "path")?;
    let (volume, route) = engine
        .resolve_source_volume(&located.volume_id, Some(&probe))
        .await
        .ok_or(Failure::Unavailable("sourceVolume"))?;
    if !route.is_some_and(RoutedKind::is_archive) {
        return refuse(ExtractOnly::NotAnArchive { path: shown });
    }
    let archive = volume
        .as_any()
        .downcast_ref::<ArchiveVolume>()
        .ok_or_else(|| Failure::internal("an archive route served a volume that isn't an archive"))?;
    let index = archive.index().await.map_err(|error| match error {
        VolumeError::NeedsPassword { .. } => {
            Failure::Tool(ExtractRefusal::Extract(ExtractOnly::Encrypted { path: shown.clone() }))
        }
        VolumeError::NotFound(_) => Failure::Tool(ExtractRefusal::Transfer(TransferRefusal::SourceUnavailable {
            path: shown.clone(),
            state: SourceState::Gone,
        })),
        _ => Failure::Tool(ExtractRefusal::Extract(ExtractOnly::ArchiveUnreadable {
            path: shown.clone(),
        })),
    })?;
    let inner = at
        .strip_prefix(volume.root())
        .map(|inner| inner.wire().into_owned())
        .ok_or_else(|| Failure::internal("the archive serving a path isn't on its path"))?;
    match index.is_directory(&inner) {
        None => {
            return Err(Failure::Tool(ExtractRefusal::Transfer(
                TransferRefusal::SourceUnavailable {
                    path: shown,
                    state: SourceState::Gone,
                },
            )));
        }
        Some(false) => return refuse(ExtractOnly::NotAFolder { path: shown }),
        Some(true) => {}
    }
    survey(&index, &inner, &shown, limits)?;

    let entries = volume.list_directory_as_source(&at).await.map_err(|_| {
        Failure::Tool(ExtractRefusal::Extract(ExtractOnly::ArchiveUnreadable {
            path: shown.clone(),
        }))
    })?;
    if entries.is_empty() {
        return refuse(ExtractOnly::EmptyArchive { path: shown });
    }
    Ok(Listed::Ready {
        request: Box::new(TransferRequest {
            paths: entries
                .iter()
                .map(|entry| WriteSourceText(entry.path.wire().into_owned()))
                .collect(),
            volume_id: Some(located.volume_id),
            destination: WriteTargetText(request.destination.0.clone()),
            destination_volume_id: request.destination_volume_id.clone(),
            on_conflict: request.on_conflict,
            dry_run: request.dry_run,
        }),
        rejected: index.quarantined().len(),
    })
}

/// Walk what an extract would take: refuse an encrypted entry, and more entries or bytes than
/// the limits. Reads the cached index the listing reads, so the two never disagree.
fn survey(index: &ArchiveIndex, inner: &str, shown: &str, limits: Limits) -> Result<(), Failure<ExtractRefusal>> {
    let top = index.list(inner).map_or(0, |nodes| nodes.len());
    if top > limits.top_level {
        return refuse(ExtractOnly::TooManyEntries {
            path: shown.to_string(),
            entries: top,
            most: limits.top_level,
        });
    }
    // Nothing here is encrypted, and the walk has nothing else to find, when the archive holds no
    // encrypted entry and no count or size can overrun: the walk still runs, for the limits.
    let (mut entries, mut bytes) = (0usize, 0u64);
    let mut folders = vec![inner.to_string()];
    while let Some(folder) = folders.pop() {
        for node in index.list(&folder).unwrap_or_default() {
            if node.encrypted {
                return refuse(ExtractOnly::Encrypted {
                    path: shown.to_string(),
                });
            }
            entries += 1;
            if entries > limits.entries {
                return refuse(ExtractOnly::TooManyEntries {
                    path: shown.to_string(),
                    entries,
                    most: limits.entries,
                });
            }
            bytes = bytes.saturating_add(node.size.unwrap_or(0));
            if bytes > limits.bytes {
                return refuse(ExtractOnly::TooLarge {
                    path: shown.to_string(),
                    most_bytes: limits.bytes,
                });
            }
            if node.is_dir {
                folders.push(node.path);
            }
        }
    }
    Ok(())
}

/// What an extract answers: the copy's answer, and how many names the archive's reader rejected.
pub(super) struct ExtractAnswer {
    answer: TransferAnswer,
    rejected: usize,
}

/// The tool: a copy of an archive's entries over the transfer layer.
struct ExtractArchive;

impl Tool for ExtractArchive {
    type Request = ExtractRequest;
    type Answer = ExtractAnswer;
    type Refusal = ExtractRefusal;

    async fn run(
        host: &Host,
        call: &CallCtx,
        request: ExtractRequest,
    ) -> Result<ExtractAnswer, Failure<ExtractRefusal>> {
        let (copy, rejected) = match list(host, &request, LIMITS).await? {
            Listed::Ready { request, rejected } => (request, rejected),
            Listed::Miss(miss) => {
                return Ok(ExtractAnswer {
                    answer: TransferAnswer::Miss(miss),
                    rejected: 0,
                });
            }
        };
        let answer = start_up_to(host, call, TransferKind::Copy, &copy, LIMITS.top_level)
            .await
            .map_err(lift)?;
        Ok(ExtractAnswer { answer, rejected })
    }

    fn shape(answer: ExtractAnswer, _budget: usize) -> Value {
        let mut shaped = shape_transfer(answer.answer);
        if let Value::Object(map) = &mut shaped {
            // An extract is a copy to the engine and the journal; to a model it's an extract.
            if map.contains_key("started") {
                map.insert("started".into(), "extract".into());
            }
            if let Some(entries) = map.remove("wouldCopy") {
                map.insert("wouldExtract".into(), entries);
            }
            if answer.rejected > 0 && (map.contains_key("started") || map.contains_key("wouldExtract")) {
                map.insert("archiveEntriesRejected".into(), answer.rejected.into());
                map.insert(
                    "archiveEntriesRejectedNote".into(),
                    "The archive holds entries named with .. or nested too deep for any folder; they stay in the archive and extract nowhere.".into(),
                );
            }
        }
        shaped
    }
}

/// `extract_archive`: extract an archive's entries into a folder, planned and gated first,
/// credited to the caller.
pub async fn extract_archive(host: &Host, ctx: &CallCtx, params: &Value) -> ToolAnswer {
    crate::json::run::<ExtractArchive>(host, ctx, params).await
}

/// Plan an extract from a call's params, for the host's ask: the intent a person is shown and
/// agrees to. `Ok(None)` is an end that couldn't be placed, which the call itself answers.
pub async fn plan_extract(host: &Host, params: &Value) -> Result<Option<WriteIntent>, ToolFailure> {
    let request = decode_request::<ExtractRequest>(params)?;
    let planned = async {
        match list(host, &request, LIMITS).await? {
            Listed::Miss(_) => Ok(None),
            Listed::Ready { request: copy, .. } => {
                match plan_up_to(host, TransferKind::Copy, &copy, LIMITS.top_level)
                    .await
                    .map_err(lift)?
                {
                    Planned::Ready(intent) => Ok(Some(*intent)),
                    Planned::Miss(_) => Ok(None),
                }
            }
        }
    };
    planned
        .await
        .map_err(|failure: Failure<ExtractRefusal>| failure_for::<ExtractRequest, _>(failure, params))
}

#[cfg(test)]
mod tests;
