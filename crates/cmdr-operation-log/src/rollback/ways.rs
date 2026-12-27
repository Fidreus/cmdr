//! Whether a path still leads where it led when the operation ran, by what the operation wrote down
//! (`store/ways.rs`; `DETAILS.md` § "Where a transfer's folders led").
//!
//! **Data-safety-critical**: behind a link, this is what lets an undo delete. It takes the folder's own
//! place, or its node, seen again now and equal; ❌ never a date.

use std::time::Duration;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::file_identity::FileId;
use cmdr_fs::volume::{Volume, VolumeId};
use rusqlite::Connection;

use super::super::store::{LedTo, UnitReader, ways::read_ways};
use super::live_roots::LiveRoots;
use crate::rt::Instant;
use crate::types::OperationId;

/// Where the folders an operation started with led then, spelled as the undo's units are.
#[derive(Default)]
pub(super) struct WaysThen(Vec<WayThen>);

struct WayThen {
    volume_id: VolumeId,
    at: AppPathBuf,
    led_to: PlaceThen,
    /// Whether it led there still when last asked, and when that was.
    asked: Option<(Instant, bool)>,
}

enum PlaceThen {
    At(AppPathBuf),
    Node(FileId),
}

impl WaysThen {
    /// What `op_id` wrote down. One that can't be read or placed is left out, and proves nothing.
    pub(super) fn read(
        conn: &Connection,
        op_id: &OperationId,
        reader: &UnitReader<'_>,
        live_roots: &mut LiveRoots<'_>,
    ) -> Self {
        let recorded = read_ways(conn, op_id).unwrap_or_else(|e| {
            log::warn!(target: "operation_log", "rollback: where the folders of {op_id} led didn't read: {e}");
            Vec::new()
        });
        let mut placed = |volume_id: &VolumeId, text: &str| {
            let path = reader.path_of(volume_id, text).ok()?;
            live_roots.place(volume_id, path).ok()
        };
        let ways = recorded.into_iter().filter_map(|way| {
            let at = placed(&way.volume_id, &way.at)?;
            let led_to = match way.led_to {
                LedTo::Place(place) => PlaceThen::At(placed(&way.volume_id, &place)?),
                LedTo::Node(node) => PlaceThen::Node(node),
            };
            Some(WayThen {
                volume_id: way.volume_id,
                at,
                led_to,
                asked: None,
            })
        });
        Self(ways.collect())
    }

    /// The next question asks the volume again.
    pub(super) fn forget(&mut self) {
        for way in &mut self.0 {
            way.asked = None;
        }
    }

    /// How many folders on the way to `path`, from the top, lead where they led, links and all: the names
    /// of the deepest folder above it that was written down. ❗ Zero, "ask about each", where nothing was,
    /// or that folder leads somewhere else by now. An answer holds for `holds`.
    pub(super) async fn folders_that_lead(
        &mut self,
        (volume_id, volume): (&VolumeId, &dyn Volume),
        path: &AppPath,
        holds: Duration,
    ) -> usize {
        let Some(folder) = path.parent() else { return 0 };
        let covers = |way: &&mut WayThen| way.volume_id == *volume_id && folder.starts_with(&way.at);
        let Some(way) = self
            .0
            .iter_mut()
            .filter(covers)
            .max_by_key(|way| way.at.names().count())
        else {
            return 0;
        };
        let now = crate::rt::now();
        let leads = match way.asked {
            Some((at, leads)) if now.duration_since(at) < holds => leads,
            _ => {
                let leads = match &way.led_to {
                    PlaceThen::At(place) => volume.resolved_path(&way.at).await.known().as_ref() == Some(place),
                    PlaceThen::Node(node) => volume.reached_node(&way.at).await.as_ref() == Some(node),
                };
                way.asked = Some((now, leads));
                leads
            }
        };
        if leads { way.at.names().count() } else { 0 }
    }
}
