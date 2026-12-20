//! The cautions a move or a trash that takes folders WHOLE gets from the engine's walk: one per
//! source and side, about the item the person named, with the first entry the walk found and how
//! many more, and every kind of ground among them.

use cmdr_operations::CarriedProtected;
use cmdr_operations::host::Grounds;

use super::place::app_path;
use super::transfer::leaf_of;
use super::transfer_refusal::TransferRefusal;
use crate::ctx::Caution;
use crate::host::{ContentGate, WriteTargetRefusal};
use crate::place::Location;

/// The cautions the protected entries a rename would carry become: one per source and side, about
/// the item the person named, with the first entry found and how many more, and every kind of
/// ground among them. The private kind is worded as the gate names the first such entry. Cmdr's
/// own data under a source refuses outright; one landing in Cmdr's data is no question, since the
/// engine leaves it out whoever agrees.
pub(super) async fn carried_cautions(
    gate: &dyn ContentGate,
    sources: &[Location],
    destination: Option<&Location>,
    carried: &[CarriedProtected],
) -> Result<Vec<Caution>, TransferRefusal> {
    let mut cautions = Vec::new();
    for source in sources {
        // The walk reports entries in the parsed spelling (`x/./p` and `x//p` are `x/p`), so the
        // places they're matched to are spelled the same way: ❌ never by the request's raw text,
        // or an entry no caution names would still ride a person's yes (`agreed_ground`).
        let source_at = typed(&source.path);
        // A trash has no destination: only what the source holds is asked.
        let landing =
            destination.map(|destination| typed(&format!("{}/{}", typed(&destination.path), leaf_of(&source_at))));
        for holds in [true, false] {
            let root = match (holds, &landing) {
                (true, _) => source_at.as_str(),
                (false, Some(landing)) => landing.as_str(),
                (false, None) => continue,
            };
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
async fn private_kind(gate: &dyn ContentGate, path: &str, holds: bool) -> Result<WriteTargetRefusal, TransferRefusal> {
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

/// App text as the engine's walk spells it: normalized through the typed path. Text no app path
/// reads stays as given (the gate has already judged it, and no entry will match it).
fn typed(text: &str) -> String {
    app_path::<TransferRefusal>(text, "paths").map_or_else(|_| text.to_string(), |path| path.wire().into_owned())
}

/// Whether `path` is `place` or sits under it, by whole components (app text, one plan's
/// spelling).
fn at_or_under(path: &str, place: &str) -> bool {
    let place = place.trim_end_matches('/');
    path == place || path.strip_prefix(place).is_some_and(|rest| rest.starts_with('/'))
}
