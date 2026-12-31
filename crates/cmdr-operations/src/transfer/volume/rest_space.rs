//! What the rest of a stopped copy needs room for: the whole less each file the stopped one brought over that
//! this one will leave alone. `DETAILS.md` § "The destination free-space pre-flight".

use std::sync::Arc;

use futures_util::stream::{self, StreamExt};

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::volume::Volume;

use super::super::super::state::WriteOperationState;
use super::super::super::transfer_tree::Walked;
use super::super::super::types::{TransferLeaves, WriteOperationError};
use super::conflict_conditional::{is_taken, landed_before, unchanged_since};
use super::listed_name::{ListedName, TopLevel, lands_at};
use super::transfer_error::WriteFailure;

/// The two sides of a copy, for [`room_for_the_rest`].
pub(super) struct Sides<'a> {
    pub(super) source: &'a Arc<dyn Volume>,
    pub(super) dest: &'a Arc<dyn Volume>,
    pub(super) dest_path: &'a AppPath,
    pub(super) leaves: &'a TransferLeaves,
}

/// How much of `total` bytes a copy that has `available` still needs, which is all of it unless it's the rest
/// of a stopped one. ❗ Only for a shortfall: it stats both sides of every file the stopped one landed, as the
/// run does when it gets to it ([`unchanged_since`]), and stops once what's left fits.
pub(super) async fn room_for_the_rest(
    state: &Arc<WriteOperationState>,
    sides: Sides<'_>,
    sources: &[AppPathBuf],
    (total, available): (u64, u64),
) -> Result<u64, WriteFailure> {
    if !state.is_a_rest() {
        return Ok(total);
    }
    let brought = brought_files(state, &sides, sources);
    let at_once = sides.source.max_concurrent_ops().min(sides.dest.max_concurrent_ops());
    let mut looks = stream::iter(brought)
        .map(|Landed { source, own_name, at }| async move {
            if state.stop_or_park_async().await {
                return Ok(None);
            }
            // One that landed as `a (1)`: with its own name free again, the run copies it.
            if at != own_name && !is_taken(state, sides.dest, &own_name).await? {
                return Ok(None);
            }
            unchanged_since(state, (sides.source, &source), (sides.dest, &at)).await
        })
        .buffer_unordered(at_once.max(1));
    let mut needed = total;
    while needed > available {
        match looks.next().await {
            None => break,
            Some(Ok(size)) => needed = needed.saturating_sub(size.unwrap_or(0)),
            Some(Err(e)) if state.work_stopped() || e.error.transport_fault().is_some() => return Err(e.into()),
            // The run meets it as the failure it is. Its bytes count until then.
            Some(Err(_)) => {}
        }
        if state.work_stopped() {
            return Err(WriteFailure::synthetic(WriteOperationError::cancelled()));
        }
    }
    Ok(needed)
}

/// A file the stopped job had landed.
struct Landed {
    source: AppPathBuf,
    /// Where it goes under the name it has at the source.
    own_name: AppPathBuf,
    /// Where it landed.
    at: AppPathBuf,
}

/// Each file the scan found that the stopped job had landed.
fn brought_files(state: &WriteOperationState, sides: &Sides<'_>, sources: &[AppPathBuf]) -> Vec<Landed> {
    let mut brought = Vec::new();
    let Some(tree) = state.transfer_tree.shared() else {
        return brought;
    };
    for source in sources {
        let TopLevel::At(place) = lands_at(sides.dest_path, source, sides.leaves, None) else {
            continue;
        };
        // The folders the walk is in: here and there.
        let mut inside: Vec<(AppPathBuf, AppPathBuf)> = Vec::new();
        let mut visit = |walked: Walked<'_>| {
            let at = |name: &str| match inside.last() {
                None => Some((source.clone(), place.clone())),
                Some((from, to)) => {
                    let name = ListedName::new(name).ok()?;
                    Some((name.under(from).ok()?, name.under(to).ok()?))
                }
            };
            match walked {
                Walked::Up => {
                    inside.pop();
                    true
                }
                Walked::Folder(name) => {
                    let below = at(name);
                    let goes_in = below.is_some();
                    inside.extend(below);
                    goes_in
                }
                Walked::File(name) => {
                    if let Some((from, to)) = at(name)
                        && let Some(landed) = landed_before(state, &from, &to)
                    {
                        let at = landed.to_owned();
                        brought.push(Landed {
                            source: from,
                            own_name: to,
                            at,
                        });
                    }
                    true
                }
            }
        };
        tree.read(|model| model.walk_files(source, &mut visit));
    }
    brought
}
