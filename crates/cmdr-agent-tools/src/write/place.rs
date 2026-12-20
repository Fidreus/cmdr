//! Placing a write's ends: a place the resolver found on a LIVE volume, or the miss that says
//! why not. A write needs a connected volume, so a saved one that isn't connected is a miss
//! pointing at `connect_volume`, ❌ never a try.

use std::collections::BTreeMap;

use cmdr_fs::app_path::{AppPathBuf, PathFlavor, app_text};
use serde::Serialize;

use crate::host::Host;
use crate::place::{
    Location, LocationInput, LocationMissResult, ResolvedLocation, VolumeFacts, resolve, volume_not_connected,
};
use crate::tool::{Failure, WireRefusal};

/// Which end of a write a miss is about.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Side {
    /// An item the write acts on.
    Source,
    /// The folder the write lands in.
    Destination,
}

/// The location contract's miss, plus which end of the write it's about.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlacedMiss {
    #[serde(flatten)]
    pub(super) miss: LocationMissResult,
    pub(super) side: Side,
}

/// The volumes the host knows right now, or "unavailable" when it supplies none.
pub(super) async fn volume_facts<R: WireRefusal>(host: &Host) -> Result<VolumeFacts, Failure<R>> {
    host.volume_facts().await.ok_or(Failure::Unavailable("volumeFacts"))
}

/// `input` placed on a live volume, or the miss for `side`.
pub(super) fn place(
    facts: &VolumeFacts,
    input: &LocationInput,
    side: Side,
) -> Result<ResolvedLocation, Box<PlacedMiss>> {
    let resolved = resolve(facts, input).map_err(|miss| {
        Box::new(PlacedMiss {
            miss: miss.into(),
            side,
        })
    })?;
    if !resolved.live {
        return Err(Box::new(PlacedMiss {
            miss: volume_not_connected(facts, &resolved),
            side,
        }));
    }
    Ok(resolved)
}

/// The app path a placed location's text spells. Text no app path reads is the caller's field,
/// refused by name.
pub(super) fn app_path<R: WireRefusal>(text: &str, field: &'static str) -> Result<AppPathBuf, Failure<R>> {
    // A volume's own paths read on any host: a phone's `/DCIM/x` on Windows is POSIX.
    app_text::parse(text)
        .or_else(|_| AppPathBuf::parse(text, PathFlavor::Posix))
        .map_err(|_| Failure::InvalidParam {
            field,
            takes: Some("an absolute path, or one starting with ~"),
        })
}

/// A `volumeId` as the location contract reads it: an empty one counts as absent.
pub(super) fn volume_id_of(given: Option<String>) -> Option<String> {
    given.filter(|id| !id.is_empty())
}

/// Every source path placed on a live volume, grouped by the volume it sits on (in the caller's
/// order within a group), or the first miss. One call is one operation and one undo, so the caller
/// refuses a result with several groups (`tag::sources_on_one_volume`).
pub(super) fn place_sources<'a>(
    facts: &VolumeFacts,
    volume_id: &Option<String>,
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeMap<String, Vec<Location>>, Box<PlacedMiss>> {
    let mut groups: BTreeMap<String, Vec<Location>> = BTreeMap::new();
    for path in paths {
        let input = LocationInput {
            volume_id: volume_id_of(volume_id.clone()),
            path: path.to_string(),
        };
        let placed = place(facts, &input, Side::Source)?;
        groups
            .entry(placed.location.volume_id.clone())
            .or_default()
            .push(placed.location);
    }
    Ok(groups)
}
