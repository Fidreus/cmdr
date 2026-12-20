//! The sensitive gate for writes that move existing things around: every source, every place a
//! write lands, and the destination's physical identity.
//!
//! A copy, move, compress, or rename OUT of a protected place is a read by another name: it would
//! put credentials where `inspect_file` reads them, or in a folder an agent can list and share.
//! So the gate runs on every source (links followed, the item's own name included), on the
//! destination folder and on every name the write would land there (a folder named `LaunchAgents`
//! copied into `~/Library` lands IN an autostart place), and on a rename's new path.
//!
//! Protected entries INSIDE a folder that's copied, moved, or compressed are the engine's, entry by
//! entry, where they sit (`ContentGate::sits_in`) and where they'd land (`ContentGate::lands_in`),
//! through `leave_out_hook`: a copy or a move that copies leaves them out and counts them, a move
//! that renames refuses unless the person's yes covered them. The gate here judges only what the
//! caller named, and the ground under those places.
//!
//! Every function here asks the host's gate again each time it's called: a start re-runs them
//! even for an intent a person agreed to, because a source or a folder on the path may have been
//! swapped for a link in the minutes the question was up.

use cmdr_fs::validation::validate_plain_leaf;

use super::place::Side;
use super::transfer_refusal::NameFault;
use super::transfer_refusal::TransferRefusal;
use crate::ctx::Caution;
use crate::host::{ContentGate, PlaceIdentity, WriteTargetRefusal};
use crate::place::Location;

/// The refusal a gate's fact becomes for a SOURCE.
fn source_refusal(path: &str, fact: WriteTargetRefusal) -> TransferRefusal {
    match fact {
        WriteTargetRefusal::Unchecked => TransferRefusal::SourceUnchecked { path: path.to_string() },
        kind => TransferRefusal::Protected {
            side: Side::Source,
            path: path.to_string(),
            kind,
        },
    }
}

/// The refusal a gate's fact becomes for a place a write LANDS in.
fn target_refusal(path: &str, fact: WriteTargetRefusal) -> TransferRefusal {
    match fact {
        WriteTargetRefusal::Unchecked => TransferRefusal::WriteTargetUnchecked { path: path.to_string() },
        kind => TransferRefusal::WriteProtected {
            path: path.to_string(),
            kind,
        },
    }
}

/// Every source passes the host's rules, or the first that doesn't is the refusal. Sequential:
/// a refusal names ONE item, and the first in the caller's order is the one they can fix.
pub(super) async fn check_sources(gate: &dyn ContentGate, sources: &[Location]) -> Result<(), TransferRefusal> {
    for source in sources {
        gate.write_source(&source.path)
            .await
            .map_err(|fact| source_refusal(&source.path, fact))?;
    }
    Ok(())
}

/// The gate for sources that LEAVE their place (a move, a trash, a rename): every source passes
/// [`check_sources`], and what protected ground rides along under each is a caution
/// ([`cautions_under`] on the source side), with Cmdr's own data refused outright. ❌ Never
/// `check_sources` alone for these: `~/Library/Application Support` passes the name rules, and
/// trashing it takes Cmdr's journal and every browser profile with it. A copy and a compress read
/// their sources in place, so the engine's leave-out (judged where each entry sits) covers them.
pub(super) async fn check_leaving_sources(
    gate: &dyn ContentGate,
    sources: &[Location],
) -> Result<Vec<Caution>, TransferRefusal> {
    check_sources(gate, sources).await?;
    // Collected first: a closure borrowed across the await would make the call's future not `Send`.
    let places: Vec<&str> = sources.iter().map(|place| place.path.as_str()).collect();
    cautions_under(gate, Side::Source, places).await
}

/// A new path (a rename's new name, an archive file a compress writes) passes the host's rules
/// for a place that takes a new entry.
pub(super) async fn check_new_path(gate: &dyn ContentGate, path: &str) -> Result<(), TransferRefusal> {
    gate.write_target(path).await.map_err(|fact| target_refusal(path, fact))
}

/// `name` as one plain, visible name an agent may choose (a rename's new name, an archive's own
/// name), or why not. The gate judges a path built from a name that passed, so it's always
/// really `folder/name`.
pub(super) fn check_agent_name(name: &str) -> Result<(), TransferRefusal> {
    let fault = |why: NameFault| TransferRefusal::NameNotPlain {
        name: name.to_string(),
        why,
    };

    validate_plain_leaf(name).map_err(|refusal| fault(refusal.into()))?;
    // Backslash separates on Windows, and no name an agent chooses needs one.
    if name.contains('\\') {
        return Err(fault(NameFault::Separator));
    }
    // A code point Cmdr reserves to spell bytes no text holds: no typed name uses one.
    if name.chars().any(cmdr_fs::app_path::is_escape) {
        return Err(fault(NameFault::Escape));
    }
    Ok(())
}

/// The destination folder, and every name the write would put in it (`leaves`, each a top-level
/// item's own name), pass the rules for a place that takes a new entry.
pub(super) async fn check_landing<'a>(
    gate: &dyn ContentGate,
    destination: &Location,
    leaves: impl IntoIterator<Item = &'a str>,
) -> Result<(), TransferRefusal> {
    check_new_path(gate, &destination.path).await?;
    let folder = destination.path.trim_end_matches('/');
    for leaf in leaves {
        check_new_path(gate, &format!("{folder}/{leaf}")).await?;
    }
    Ok(())
}

/// What a person must agree to knowingly about the ground under each place: for a SOURCE that moves
/// (or is trashed or renamed), what protected ground rides along; for a LANDING (the destination
/// plus a top-level name), what it would merge into. A source holding Cmdr's own data refuses outright.
///
/// The rules are anchored (`Library/Application Support/Google/Chrome`), so a source above the
/// anchor loses the protection its children had, and a folder landing above it merges into it.
/// Only this check sees that: the name rules judge a path, never what could sit under it.
pub(super) async fn cautions_under(
    gate: &dyn ContentGate,
    side: Side,
    places: impl IntoIterator<Item = &str>,
) -> Result<Vec<Caution>, TransferRefusal> {
    let mut cautions: Vec<Caution> = Vec::new();
    for path in places {
        let found = gate.holds_under(path).await.map_err(|fact| match side {
            Side::Source => source_refusal(path, fact),
            Side::Destination => target_refusal(path, fact),
        })?;
        // Moving what holds Cmdr's own data refuses outright: it would take the operation history
        // with it. A folder LANDING above it is no question about that data: the engine leaves out
        // every entry that would land in it, whoever agrees, so only the other kinds are asked.
        if side == Side::Source && found.contains(&WriteTargetRefusal::CmdrData) {
            return Err(TransferRefusal::HoldsCmdrData { path: path.to_string() });
        }
        let kinds: Vec<WriteTargetRefusal> = found
            .into_iter()
            .filter(|kind| *kind != WriteTargetRefusal::CmdrData)
            .collect();
        if kinds.is_empty() {
            continue;
        }
        let caution = match side {
            Side::Source => Caution::HoldsProtected {
                kinds,
                path: path.to_string(),
                inside: None,
                more: 0,
            },
            Side::Destination => Caution::LandsInProtected {
                kinds,
                path: path.to_string(),
                inside: None,
                more: 0,
            },
        };
        if !cautions.contains(&caution) {
            cautions.push(caution);
        }
    }
    Ok(cautions)
}

/// The destination's physical identity now. A place nothing can vouch for fails closed.
pub(super) async fn identity_of(
    gate: &dyn ContentGate,
    destination: &Location,
) -> Result<PlaceIdentity, TransferRefusal> {
    gate.place_identity(&destination.path)
        .await
        .map_err(|fact| target_refusal(&destination.path, fact))
}

/// The destination is still the place the plan read: the same real path, on the same node. The
/// plan's second read and the start both ask, so a link swapped in during the ask (or between the
/// yes and the start) refuses typed instead of landing the write somewhere else.
pub(super) async fn hold_destination(
    gate: &dyn ContentGate,
    destination: &Location,
    planned: &PlaceIdentity,
) -> Result<(), TransferRefusal> {
    match identity_of(gate, destination).await? == *planned {
        true => Ok(()),
        false => Err(TransferRefusal::DestinationChanged {
            path: destination.path.clone(),
        }),
    }
}
