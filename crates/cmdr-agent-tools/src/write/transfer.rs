//! The transfer layer: what a write that moves existing things (copy, move, and the tools after
//! them) plans, asks about, and starts from. `copy_items` (and `move_items` after it) calls [`plan`]
//! and [`start`] below.
//!
//! **A transfer is planned once and runs from that plan.** [`plan`] places every end on a live
//! volume, holds one source volume, runs the sensitive gate over every source and every place a
//! name lands, reads the destination's physical identity, fingerprints each source, and asks the
//! engine whether undo can reverse it. All of that is one [`WriteIntent`]. The host's ask shows
//! it to a person; [`start`] runs from it:
//!
//! - **What a person agreed to is what runs** (`CallCtx::agreed`). The start never re-derives an
//!   intent for a call a person was asked about, so the sources, destination, and policy are the
//!   ones on the dialog, whatever the params say now. With nobody asked (direct mode), the start
//!   plans from the params, then holds itself to that plan the same way.
//! - **The destination is held to where it was** (`gate::hold_destination`): the plan's second
//!   read and the start both read its real path, device, and inode again, and refuse a mismatch.
//! - **The sources are held to what they were** (`ExpectedSources`, in the intent): the engine
//!   leaves out a source that changed after the plan, at admission.
//! - The gate runs AGAIN at the start for every source and landing, since a folder on a source's
//!   path may have become a link while the question was up.
//! - **The answers are the engine's, never a question** (`StartAnswers`): a clash is skipped or
//!   kept as a second copy; protected entries inside a folder are left out and counted (a move
//!   that renames refuses instead); only the ground the question named is let through
//!   (`agreed`, place by place and kind by kind, never Cmdr's data); and when the plan said undo
//!   can reverse everything, the op runs `requires_rollbackable`.
//!
//! What the start can't close is the few milliseconds between its own re-read and the engine
//! opening the destination: no check outside the engine can hold a place open.

use std::collections::BTreeMap;

use cmdr_fs::app_path::{AppPathBuf, PathArithmetic};
use cmdr_operations::host::Grounds;
use cmdr_operations::{
    AgreedGround, CarriedProtected, ClashAnswer, ConflictResolution, ExpectedSources, PlannedWrite, Reversibility,
    SourceFingerprint, SourceUnread, StartAnswers, VolumeCopyConfig,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::gate::{cautions_under, check_landing, check_leaving_sources, check_sources, hold_destination, identity_of};
use super::intent::{ReversibilityView, plan as plan_reversibility};
use super::place::{PlacedMiss, Side, app_path, place, volume_facts, volume_id_of};
use super::tag::sources_on_one_volume;
use super::transfer_refusal::{SourceState, TransferRefusal};
use crate::ctx::{CallCtx, Caution, Consent, ToolAnswer, ToolFailure, WriteIntent};
use crate::host::{Host, WriteTargetRefusal};
use crate::json::{decode_request, failure_for, wire};
use crate::path_fields::{WriteSourceText, WriteTargetText};
use crate::place::{Location, LocationInput};
use crate::tool::Failure;

/// How many items one transfer may name.
pub(crate) const MAX_SOURCES: usize = 200;

/// Which transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    /// Land copies of the sources in the destination.
    Copy,
    /// Land the sources themselves in the destination.
    Move,
}

impl TransferKind {
    fn planned(self) -> PlannedWrite {
        match self {
            Self::Copy => PlannedWrite::Copy,
            Self::Move => PlannedWrite::Move,
        }
    }

    fn token(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "move",
        }
    }
}

/// What a name already taken at the destination gets. Never an overwrite: the engine can't yet set
/// an overwritten file aside for undo.
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub(crate) enum OnConflict {
    /// leave the item where it is; the one already at the destination stays (the default).
    Skip,
    /// land it under a free " (1)" name beside the one already there.
    KeepBoth,
}

impl OnConflict {
    fn policy(self) -> ConflictResolution {
        match self {
            Self::Skip => ConflictResolution::Skip,
            Self::KeepBoth => ConflictResolution::Rename,
        }
    }
}

/// A transfer's request: sources on one volume, one destination folder.
#[derive(Deserialize, JsonSchema, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TransferRequest {
    /// The items to transfer: absolute or ~-relative paths, all on one volume.
    #[schemars(length(min = 1, max = MAX_SOURCES))]
    pub(crate) paths: Vec<WriteSourceText>,
    /// From list_volumes or a result's location; omit for paths on a connected volume.
    pub(crate) volume_id: Option<String>,
    /// The folder the items land in: an absolute or ~-relative path.
    pub(crate) destination: WriteTargetText,
    /// The destination's volume, when it isn't the sources' own.
    pub(crate) destination_volume_id: Option<String>,
    /// What a name already taken in the destination gets. Default skip.
    pub(crate) on_conflict: Option<OnConflict>,
    /// true answers what would happen (where each item lands, what undo could reverse, any
    /// protected ground a person would be asked about) and starts nothing.
    pub(crate) dry_run: Option<bool>,
}

/// What planning found.
pub(crate) enum Planned {
    /// Every end placed and every check passed.
    Ready(Box<WriteIntent>),
    /// An end couldn't be placed: an answer, not a failure.
    Miss(Box<PlacedMiss>),
}

/// What a start did.
pub(super) enum TransferAnswer {
    /// The engine accepted it (queued or running): follow `operation_id`.
    Started {
        kind: TransferKind,
        operation_id: String,
        sources: usize,
        reversibility: Reversibility,
    },
    /// `dryRun`: the plan, and nothing else happened.
    DryRun {
        kind: TransferKind,
        intent: Box<WriteIntent>,
        /// Each top-level item: whether its name is already taken at the destination.
        taken: Vec<bool>,
    },
    /// An end couldn't be placed.
    Miss(Box<PlacedMiss>),
}

/// A transfer's wire answer.
pub(super) fn shape(answer: TransferAnswer) -> Value {
    match answer {
        TransferAnswer::Miss(miss) => wire(&*miss),
        TransferAnswer::DryRun { kind, intent, taken } => wire(&json!({
            "dryRun": true,
            // Each item, and what its name meets at the destination: it lands, it's skipped
            // because the name is taken, or it lands beside the taken one under a free name.
            (match kind {
                TransferKind::Copy => "wouldCopy",
                TransferKind::Move => "wouldMove",
            }): intent.sources.iter().zip(&taken).map(|(place, taken)| json!({
                "path": place.path,
                "name": leaf_of(&place.path),
                "result": match (taken, intent.policy) {
                    (false, _) => "lands",
                    (true, ConflictResolution::Rename) => "landsBesideTaken",
                    (true, ConflictResolution::Skip | ConflictResolution::Stop | ConflictResolution::Overwrite | ConflictResolution::OverwriteSmaller | ConflictResolution::OverwriteOlder) => "skippedTaken",
                },
            })).collect::<Vec<_>>(),
            "into": intent.destination,
            "onConflict": match intent.policy {
                ConflictResolution::Rename => "keepBoth",
                ConflictResolution::Skip | ConflictResolution::Stop | ConflictResolution::Overwrite | ConflictResolution::OverwriteSmaller | ConflictResolution::OverwriteOlder => "skip",
            },
            "foldersMerge": intent.folders_merge,
            // A person's yes would be asked for these; with nobody to ask (direct mode), the real
            // call refuses `needsPerson`.
            "cautions": intent.cautions,
            "reversibility": ReversibilityView::from(intent.reversibility),
        })),
        TransferAnswer::Started {
            kind,
            operation_id,
            sources,
            reversibility,
        } => wire(&json!({
            "started": kind.token(),
            "operationId": operation_id,
            "sources": sources,
            "reversibility": ReversibilityView::from(reversibility),
        })),
    }
}

/// Plan a transfer: place, gate, hold, fingerprint, and ask the engine about undo.
pub(crate) async fn plan(
    host: &Host,
    kind: TransferKind,
    request: &TransferRequest,
) -> Result<Planned, Failure<TransferRefusal>> {
    if request.paths.is_empty() || request.paths.len() > MAX_SOURCES {
        return Err(Failure::InvalidParam {
            field: "paths",
            takes: Some("1 to 200 paths"),
        });
    }
    let engine = host.engine().ok_or(Failure::Unavailable("engine"))?;
    let gate = host.content_gate().ok_or(Failure::Unavailable("contentGate"))?;
    let facts = volume_facts(host).await?;

    let destination = match place(
        &facts,
        &LocationInput {
            volume_id: volume_id_of(request.destination_volume_id.clone()),
            path: request.destination.0.clone(),
        },
        Side::Destination,
    ) {
        Ok(placed) => placed.location,
        Err(miss) => return Ok(Planned::Miss(miss)),
    };

    // One source volume per call: one call is one operation and one undo.
    let mut groups: BTreeMap<String, Vec<Location>> = BTreeMap::new();
    for path in &request.paths {
        let input = LocationInput {
            volume_id: volume_id_of(request.volume_id.clone()),
            path: path.0.clone(),
        };
        match place(&facts, &input, Side::Source) {
            Ok(placed) => groups
                .entry(placed.location.volume_id.clone())
                .or_default()
                .push(placed.location),
            Err(miss) => return Ok(Planned::Miss(miss)),
        }
    }
    let (volume_id, sources, source_paths) =
        sources_on_one_volume(groups, |groups| TransferRefusal::SourcesSpanVolumes { groups })?;

    // A volume's root has no name to land under, so no landing could be judged for it.
    if source_paths.iter().any(|path| path.file_name().is_none()) {
        return Err(Failure::InvalidParam {
            field: "paths",
            takes: Some("items inside a folder, never a volume's root"),
        });
    }

    // The sensitive gate, before anything is read or fingerprinted.
    check_sources(&**gate, &sources).await.map_err(Failure::Tool)?;
    let leaves = leaf_names(&source_paths);
    check_landing(&**gate, &destination, leaves.iter().map(String::as_str))
        .await
        .map_err(Failure::Tool)?;
    let identity = identity_of(&**gate, &destination).await.map_err(Failure::Tool)?;
    // A copy merges a folder into a same-named folder; an agent's move skips that clash except
    // between two volumes that aren't both local disks (`StartAnswers::skips_folder_merges`).
    let folders_merge = match kind {
        TransferKind::Copy => true,
        TransferKind::Move => {
            engine
                .move_merges_folders(&volume_id, &source_paths, &destination.volume_id, &destination.path)
                .await
        }
    };
    let mut cautions = cautions_of(engine, &**gate, kind, folders_merge, &sources, &destination, &leaves).await?;
    // A move that renames carries every folder whole: the engine walks it, and every entry it
    // finds is a question for a person, ❌ never a silent carry. The yes then covers exactly them.
    let carried = match kind {
        TransferKind::Copy => Vec::new(),
        TransferKind::Move => engine
            .protected_a_move_carries(&volume_id, &source_paths, &destination.volume_id, &destination.path)
            .await
            .map_err(|unchecked| Failure::Tool(TransferRefusal::SourceUnchecked { path: unchecked.path }))?,
    };
    for caution in carried_cautions(&**gate, &sources, &destination, &carried)
        .await
        .map_err(Failure::Tool)?
    {
        if !cautions.contains(&caution) {
            cautions.push(caution);
        }
    }

    let expected = fingerprint(engine, &volume_id, &source_paths, &sources).await?;

    let policy = request.on_conflict.map_or(ConflictResolution::Skip, OnConflict::policy);
    let mut intent = plan_reversibility(
        engine,
        kind.planned(),
        volume_id,
        sources,
        source_paths,
        Some(destination),
        policy,
    )
    .await;
    intent.destination_identity = Some(identity);
    intent.expected_sources = Some(expected);
    intent.cautions = cautions;
    intent.carried = carried;
    intent.folders_merge = folders_merge;
    Ok(Planned::Ready(Box::new(intent)))
}

/// The cautions the protected entries a rename would carry become: one per source and side, about
/// the item the person named, with the first entry found and how many more, and every kind of
/// ground among them. The private kind is worded as the gate names the first such entry. Cmdr's
/// own data under a source refuses outright; one landing in Cmdr's data is no question, since the
/// engine leaves it out whoever agrees.
async fn carried_cautions(
    gate: &dyn crate::host::ContentGate,
    sources: &[Location],
    destination: &Location,
    carried: &[CarriedProtected],
) -> Result<Vec<Caution>, TransferRefusal> {
    let mut cautions = Vec::new();
    let folder = destination.path.trim_end_matches('/');
    for source in sources {
        let landing = format!("{folder}/{}", leaf_of(&source.path));
        for holds in [true, false] {
            let root = if holds { source.path.as_str() } else { landing.as_str() };
            let found: Vec<&CarriedProtected> = carried
                .iter()
                .filter(|hit| matches!(hit, CarriedProtected::Holds { .. }) == holds && at_or_under(hit.path(), root))
                .collect();
            let Some(first) = found.first() else { continue };
            let grounds = found.iter().fold(Grounds::NONE, |all, hit| all.with(hit.grounds()));
            if holds && grounds.cmdr_data {
                return Err(TransferRefusal::HoldsCmdrData {
                    path: first.path().to_string(),
                });
            }
            let mut kinds = Vec::new();
            if grounds.private {
                let private = found
                    .iter()
                    .find(|hit| hit.grounds().private)
                    .map_or(first.path(), |hit| hit.path());
                kinds.push(private_kind(gate, private, holds).await?);
            }
            if grounds.autostart {
                kinds.push(WriteTargetRefusal::Autostart);
            }
            if kinds.is_empty() {
                continue;
            }
            let (path, inside) = (root.to_string(), Some(first.path().to_string()));
            let more = u32::try_from(found.len() - 1).unwrap_or(u32::MAX);
            cautions.push(match holds {
                true => Caution::HoldsProtected {
                    kinds,
                    path,
                    inside,
                    more,
                },
                false => Caution::LandsInProtected {
                    kinds,
                    path,
                    inside,
                    more,
                },
            });
        }
    }
    Ok(cautions)
}

/// Which private kind the gate names `path` (or what sits under it) as. A name the gate doesn't
/// word stays protected as credentials, the gentlest reading; one nobody can vouch for fails
/// closed.
async fn private_kind(
    gate: &dyn crate::host::ContentGate,
    path: &str,
    holds: bool,
) -> Result<WriteTargetRefusal, TransferRefusal> {
    let probe = format!("{}/x", path.trim_end_matches('/'));
    let (first, under) = match holds {
        true => (gate.write_source(path).await, gate.write_source(&probe).await),
        false => (gate.write_target(path).await, gate.write_target(&probe).await),
    };
    match first.err().or(under.err()) {
        Some(WriteTargetRefusal::Unchecked) => Err(TransferRefusal::SourceUnchecked { path: path.to_string() }),
        Some(
            kind @ (WriteTargetRefusal::Credentials
            | WriteTargetRefusal::BrowserData
            | WriteTargetRefusal::MessageStore),
        ) => Ok(kind),
        _ => Ok(WriteTargetRefusal::Credentials),
    }
}

/// Whether `path` is `place` or sits under it, by whole components (app text, one plan's
/// spelling).
fn at_or_under(path: &str, place: &str) -> bool {
    let place = place.trim_end_matches('/');
    path == place || path.strip_prefix(place).is_some_and(|rest| rest.starts_with('/'))
}

/// An app path's last name.
fn leaf_of(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

/// The ground a person agreed to, as the engine checks it: every place a caution named with its
/// kinds (a source above an anchored rule, an existing landing a folder merges into), and every
/// entry the plan's walk found, exactly (a caution about those names its item, never the whole
/// item's ground). Empty with nobody asked.
fn agreed_ground(intent: &WriteIntent) -> AgreedGround {
    let mut agreed = AgreedGround::nothing();
    for caution in &intent.cautions {
        let (Caution::HoldsProtected {
            kinds, path, inside, ..
        }
        | Caution::LandsInProtected {
            kinds, path, inside, ..
        }) = caution;
        let (Some(place), None) = (app_path_text(path), inside) else {
            continue;
        };
        let grounds = grounds_of(kinds);
        match caution {
            Caution::HoldsProtected { .. } => agreed.carried.push((place, grounds)),
            Caution::LandsInProtected { .. } => agreed.landing.push((place, grounds)),
        }
    }
    for hit in &intent.carried {
        let Some(place) = app_path_text(hit.path()) else {
            continue;
        };
        match hit {
            CarriedProtected::Holds { grounds, .. } => agreed.carried.push((place, *grounds)),
            CarriedProtected::LandsIn { grounds, .. } => agreed.landing.push((place, *grounds)),
        }
    }
    agreed
}

fn app_path_text(text: &str) -> Option<AppPathBuf> {
    app_path::<TransferRefusal>(text, "paths").ok()
}

/// The engine's kinds for a caution's.
fn grounds_of(kinds: &[WriteTargetRefusal]) -> Grounds {
    kinds.iter().fold(Grounds::NONE, |all, kind| {
        all.with(match kind {
            WriteTargetRefusal::Autostart => Grounds {
                autostart: true,
                ..Grounds::NONE
            },
            WriteTargetRefusal::CmdrData => Grounds {
                cmdr_data: true,
                ..Grounds::NONE
            },
            WriteTargetRefusal::Unchecked => Grounds::NONE,
            WriteTargetRefusal::Credentials | WriteTargetRefusal::BrowserData | WriteTargetRefusal::MessageStore => {
                Grounds {
                    private: true,
                    ..Grounds::NONE
                }
            }
        })
    })
}

/// What a person must agree to knowingly: a source that MOVES takes the protected ground under it
/// along (its protection is where it sits), and any folder that lands where it merges into
/// protected or autostart ground (`Library` into `~` merges into `~/Library/LaunchAgents`).
/// A copy carries nothing along: the engine leaves protected entries out of it. A landing nothing
/// is at yet merges into nothing, so it's no caution: the engine still judges each entry where it
/// lands, and a start that finds one there since recomputes and refuses `needsPerson`.
async fn cautions_of(
    engine: &cmdr_operations::Operations,
    gate: &dyn crate::host::ContentGate,
    kind: TransferKind,
    folders_merge: bool,
    sources: &[Location],
    destination: &Location,
    leaves: &[String],
) -> Result<Vec<Caution>, Failure<TransferRefusal>> {
    let mut cautions = Vec::new();
    if kind == TransferKind::Move {
        cautions = check_leaving_sources(gate, sources).await.map_err(Failure::Tool)?;
    }
    // A landing merges only where a source folder meets a folder already there, and only where
    // folders merge at all (an agent's move skips that clash on most routes).
    let folder = destination.path.trim_end_matches('/');
    let mut landings: Vec<String> = Vec::with_capacity(leaves.len());
    if folders_merge {
        for (source, leaf) in sources.iter().zip(leaves) {
            let landing = format!("{folder}/{leaf}");
            if is_folder(engine, &source.volume_id, &source.path).await
                && is_folder(engine, &destination.volume_id, &landing).await
            {
                landings.push(landing);
            }
        }
    }
    for caution in cautions_under(gate, Side::Destination, landings.iter().map(String::as_str))
        .await
        .map_err(Failure::Tool)?
    {
        if !cautions.contains(&caution) {
            cautions.push(caution);
        }
    }
    Ok(cautions)
}

/// Whether a folder is at `place` (app text) on `volume_id` now. A place that can't be read
/// counts as one: the stricter answer, since it can only add a question.
async fn is_folder(engine: &cmdr_operations::Operations, volume_id: &str, place: &str) -> bool {
    let Ok(path) = app_path::<TransferRefusal>(place, "paths") else {
        return true;
    };
    match engine.resolve_source_volume(volume_id, Some(&path)).await {
        Some((volume, _)) => match volume.exists(&path).await {
            true => volume.is_directory(&path).await.unwrap_or(true),
            false => false,
        },
        None => true,
    }
}

/// Whether anything is at `place` (app text) on `volume_id` now. A place that can't be read counts
/// as taken: the stricter answer, since it can only add a skip to what the dry run says.
async fn is_taken(engine: &cmdr_operations::Operations, volume_id: &str, place: &str) -> bool {
    let Ok(path) = app_path::<TransferRefusal>(place, "paths") else {
        return true;
    };
    match engine.resolve_source_volume(volume_id, Some(&path)).await {
        Some((volume, _)) => volume.exists(&path).await,
        None => true,
    }
}

/// Each top-level item's own name: what lands in the destination.
fn leaf_names(sources: &[AppPathBuf]) -> Vec<String> {
    sources
        .iter()
        .filter_map(|path| path.file_name().map(|name| name.wire().into_owned()))
        .collect()
}

/// What each source is right now, as the engine's binding reads it. A source that can't be read
/// refuses, ❌ never silently dropped: a transfer of nothing must not answer "started".
async fn fingerprint(
    engine: &cmdr_operations::Operations,
    volume_id: &str,
    paths: &[AppPathBuf],
    places: &[Location],
) -> Result<ExpectedSources, Failure<TransferRefusal>> {
    let (volume, _route) = engine
        .resolve_source_volume(volume_id, paths.first().map(|path| &**path))
        .await
        .ok_or(Failure::Unavailable("sourceVolume"))?;
    let mut entries = Vec::with_capacity(paths.len());
    for (path, place) in paths.iter().zip(places) {
        match SourceFingerprint::read_on(volume.as_ref(), path).await {
            Ok(fingerprint) => entries.push((path.clone(), fingerprint)),
            Err(why) => {
                return Err(Failure::Tool(TransferRefusal::SourceUnavailable {
                    path: place.path.clone(),
                    state: match why {
                        SourceUnread::Gone => SourceState::Gone,
                        SourceUnread::Unreadable => SourceState::Unreadable,
                    },
                }));
            }
        }
    }
    Ok(ExpectedSources::new(entries))
}

/// The clash answer an intent's policy runs as. A policy no agent start may use is the host's
/// break, never a quiet downgrade.
fn clash_answer<R>(policy: ConflictResolution) -> Result<ClashAnswer, Failure<R>> {
    match policy {
        ConflictResolution::Skip => Ok(ClashAnswer::Skip),
        ConflictResolution::Rename => Ok(ClashAnswer::KeepBoth),
        other => Err(Failure::internal(format!(
            "an agent's transfer can't run with the {other:?} policy"
        ))),
    }
}

/// What the engine answers by itself: the clash answer; when the plan said undo can reverse ALL
/// of it, the promise to do nothing beyond undo (`requires_rollbackable`); and the ground a
/// person said yes to knowingly (`agreed`: each place and kind the question named, and each entry
/// the walk found; the engine lets nothing else through). With nobody asked, nothing. A transfer a
/// person agreed to with a
/// "not rollbackable" or "unknown" verdict showing runs without the promise.
fn answers_for(on_clash: ClashAnswer, intent: &WriteIntent, agreed: bool) -> StartAnswers {
    StartAnswers {
        on_clash,
        requires_rollbackable: matches!(intent.reversibility, Reversibility::FullyRollbackable),
        agreed: match agreed {
            true => agreed_ground(intent),
            false => AgreedGround::nothing(),
        },
        // An agent's move skips a folder meeting a folder, as the plan's verdict assumed
        // (`intent::plan` asks `plan_reversibility` with the same bit).
        skips_folder_merges: true,
    }
}

/// Start the transfer, from what a person agreed to when they were asked, else from a fresh plan.
pub(super) async fn start(
    host: &Host,
    call: &CallCtx,
    kind: TransferKind,
    request: &TransferRequest,
) -> Result<TransferAnswer, Failure<TransferRefusal>> {
    // A dry run answers a fresh plan and starts nothing, whatever a person agreed to.
    if request.dry_run == Some(true) {
        return Ok(match plan(host, kind, request).await? {
            Planned::Ready(intent) => {
                let mut taken = Vec::with_capacity(intent.sources.len());
                if let (Some(engine), Some(destination)) = (host.engine(), intent.destination.as_ref()) {
                    let folder = destination.path.trim_end_matches('/');
                    for source in &intent.sources {
                        let landing = format!("{folder}/{}", leaf_of(&source.path));
                        taken.push(is_taken(engine, &destination.volume_id, &landing).await);
                    }
                }
                TransferAnswer::DryRun { kind, intent, taken }
            }
            Planned::Miss(miss) => TransferAnswer::Miss(miss),
        });
    }
    let engine = host.engine().ok_or(Failure::Unavailable("engine"))?;
    let gate = host.content_gate().ok_or(Failure::Unavailable("contentGate"))?;

    let intent = match &call.consent {
        // What the person said yes to. ❌ Never re-derived from the request.
        Consent::Agreed(agreed) if agreed.kind == kind.planned() => (**agreed).clone(),
        Consent::Agreed(_) => {
            return Err(Failure::internal(
                "the question the person answered was about another kind of write",
            ));
        }
        Consent::NobodyToAsk | Consent::NotAsked => match plan(host, kind, request).await? {
            // The ask found nothing to ask about (an end it couldn't place), and now every end
            // places: a person was never shown this, so it doesn't run.
            Planned::Ready(_) if matches!(call.consent, Consent::NotAsked) => {
                return Err(Failure::Tool(TransferRefusal::ChangedWhileAsking));
            }
            Planned::Ready(intent) => *intent,
            Planned::Miss(miss) => return Ok(TransferAnswer::Miss(miss)),
        },
    };
    let (Some(destination), Some(planned_identity), Some(expected)) = (
        intent.destination.clone(),
        intent.destination_identity.clone(),
        intent.expected_sources.clone(),
    ) else {
        return Err(Failure::internal(
            "the transfer's intent lacks its destination or sources",
        ));
    };

    // Held to what was planned: the gate over every end again (a folder on a source's path may
    // have become a link meanwhile), and the destination where it was.
    let source_paths: Vec<AppPathBuf> = intent
        .sources
        .iter()
        .map(|place| app_path(&place.path, "paths"))
        .collect::<Result<_, _>>()?;
    check_sources(&**gate, &intent.sources).await.map_err(Failure::Tool)?;
    let leaves = leaf_names(&source_paths);
    check_landing(&**gate, &destination, leaves.iter().map(String::as_str))
        .await
        .map_err(Failure::Tool)?;
    hold_destination(&**gate, &destination, &planned_identity)
        .await
        .map_err(Failure::Tool)?;
    // The yes covers the cautions the question showed, no more: ground that appeared since (a
    // link swapped in above a profile) is a new question, and with nobody asked there is no yes.
    // What a rename would carry isn't walked again here: the engine walks after admission and
    // refuses anything the yes didn't cover (`StartAnswers::agreed`).
    let cautions = cautions_of(
        engine,
        &**gate,
        kind,
        intent.folders_merge,
        &intent.sources,
        &destination,
        &leaves,
    )
    .await?;
    let new_ground = cautions.iter().any(|caution| !intent.cautions.contains(caution));
    if new_ground || (!intent.cautions.is_empty() && call.agreed().is_none()) {
        let mut cautions = cautions;
        for caution in &intent.cautions {
            if !cautions.contains(caution) {
                cautions.push(caution.clone());
            }
        }
        return Err(Failure::Tool(TransferRefusal::NeedsPerson { cautions }));
    }

    let sink = engine
        .host()
        .operation_sink()
        .ok_or(Failure::Unavailable("operationSink"))?;
    let config = VolumeCopyConfig {
        answers: Some(answers_for(
            clash_answer(intent.policy)?,
            &intent,
            call.agreed().is_some(),
        )),
        ..VolumeCopyConfig::default()
    };
    let sources = source_paths.len();
    let started = match kind {
        TransferKind::Copy => {
            engine
                .start_volume_copy(
                    sink,
                    intent.volume_id.clone(),
                    source_paths,
                    destination.volume_id.clone(),
                    destination.path.clone(),
                    config,
                    call.initiator,
                    Some(expected),
                )
                .await
        }
        TransferKind::Move => {
            engine
                .start_volume_move(
                    sink,
                    intent.volume_id.clone(),
                    source_paths,
                    destination.volume_id.clone(),
                    destination.path.clone(),
                    config,
                    call.initiator,
                    Some(expected),
                )
                .await
        }
    }
    .map_err(|error| Failure::Tool(TransferRefusal::EngineRefused { error: Box::new(error) }))?;
    Ok(TransferAnswer::Started {
        kind,
        operation_id: started.operation_id,
        sources,
        reversibility: intent.reversibility,
    })
}

/// Plan a transfer from a call's params, for the host's ask: the intent a person is shown and
/// agrees to. `Ok(None)` is an end that couldn't be placed, which the call itself answers (a miss
/// is an answer, and nobody is asked about it).
pub async fn plan_transfer(
    host: &Host,
    kind: TransferKind,
    params: &Value,
) -> Result<Option<WriteIntent>, ToolFailure> {
    let request = decode_request::<TransferRequest>(params)?;
    match plan(host, kind, &request).await {
        Ok(Planned::Ready(intent)) => Ok(Some(*intent)),
        Ok(Planned::Miss(_)) => Ok(None),
        Err(failure) => Err(failure_for::<TransferRequest, _>(failure, params)),
    }
}

/// Start a transfer from a call's params and what a person agreed to (`CallCtx::agreed`).
pub async fn start_transfer(host: &Host, call: &CallCtx, kind: TransferKind, params: &Value) -> ToolAnswer {
    let request = decode_request::<TransferRequest>(params)?;
    match start(host, call, kind, &request).await {
        Ok(answer) => Ok(shape(answer)),
        Err(failure) => Err(failure_for::<TransferRequest, _>(failure, params)),
    }
}

#[cfg(test)]
pub(super) mod tests;
