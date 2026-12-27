//! Where the folders a copy or a move ran between really were (`operations.ways`, outside the
//! ladder; `DETAILS.md` § "Where a transfer's folders led"). An undo trusts a link on the way to
//! either end only while the path still leads there.
//!
//! The text is JSON with explicit field names, so `sqlite3` reads it as is. ❗ The spelling is
//! durable: a name here is a schema fact. A text that isn't exactly what [`encode`] writes says
//! nothing, and an undo behind a link then keeps what it would have deleted.

use cmdr_fs::file_identity::FileId;
use cmdr_fs::volume::VolumeId;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::OperationLogStoreError;
use crate::types::OperationId;

/// One folder an operation started with, and where its path led then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Way {
    /// The volume the operation's rows name it by.
    pub volume_id: VolumeId,
    /// The folder's path, spelled as a row's folder is.
    pub at: String,
    /// Where that led.
    pub led_to: LedTo,
}

/// Where a path led, as its volume told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedTo {
    /// Its own place, every link on the way followed, spelled like [`Way::at`].
    Place(String),
    /// Its node, on a server that names no place (SMB, NFS).
    Node(FileId),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    volume: String,
    at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    node: Option<u64>,
}

/// The column text for `ways`. One whose node needs more than 64 bits is left out.
pub(crate) fn encode(ways: &[Way]) -> String {
    let stored: Vec<Stored> = ways
        .iter()
        .filter_map(|way| {
            let (place, device, node) = match &way.led_to {
                LedTo::Place(place) => (Some(place.clone()), None, None),
                LedTo::Node(id) => (None, Some(id.device().raw()), Some(id.node_u64()?)),
            };
            Some(Stored {
                volume: way.volume_id.to_string(),
                at: way.at.clone(),
                place,
                device,
                node,
            })
        })
        .collect();
    serde_json::to_string(&stored).expect("a list of texts and numbers always serializes")
}

/// The ways `text` holds, or none when it isn't what [`encode`] writes.
fn decode(text: &str) -> Vec<Way> {
    let stored: Vec<Stored> = serde_json::from_str(text).unwrap_or_default();
    let ways = stored.into_iter().map(|way| {
        let led_to = match (way.place, way.device, way.node) {
            (Some(place), None, None) => LedTo::Place(place),
            (None, Some(device), Some(node)) => LedTo::Node(FileId::from_stored(device, u128::from(node))),
            _ => return None,
        };
        Some(Way {
            volume_id: VolumeId::from_wire(way.volume),
            at: way.at,
            led_to,
        })
    });
    ways.collect::<Option<_>>().unwrap_or_default()
}

/// What `op_id` wrote down of its folders. None for an operation from before they were kept.
pub(crate) fn read_ways(conn: &Connection, op_id: &OperationId) -> Result<Vec<Way>, OperationLogStoreError> {
    let text: Option<Option<String>> = conn
        .prepare_cached("SELECT ways FROM operations WHERE op_id = ?1")?
        .query_row(rusqlite::params![op_id], |row| row.get(0))
        .optional()?;
    Ok(text.flatten().map(|text| decode(&text)).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmdr_fs::testing::test_volume_id;

    /// The durable spelling, and that it reads back whole.
    #[test]
    fn the_text_is_stable_and_reads_back() {
        let ways = vec![
            Way {
                volume_id: test_volume_id("root"),
                at: "/Users/test_user_1/Dropbox".into(),
                led_to: LedTo::Place("/Volumes/Big/Dropbox".into()),
            },
            Way {
                volume_id: test_volume_id("nas"),
                at: "/current".into(),
                led_to: LedTo::Node(FileId::from_stored(3, 9)),
            },
        ];
        let text = encode(&ways);
        assert_eq!(
            text,
            r#"[{"volume":"root","at":"/Users/test_user_1/Dropbox","place":"/Volumes/Big/Dropbox"},{"volume":"nas","at":"/current","device":3,"node":9}]"#
        );
        assert_eq!(decode(&text), ways);
    }

    #[test]
    fn a_damaged_text_says_nothing() {
        for damaged in [
            "",
            "{}",
            r#"[{"volume":"nas","at":"/a"}]"#,
            r#"[{"volume":"nas","at":"/a","place":"/b","node":1,"device":1}]"#,
            r#"[{"volume":"nas","at":"/a","node":1}]"#,
            r#"[{"volume":"nas","at":"/a","place":"/b","extra":1}]"#,
        ] {
            assert_eq!(decode(damaged), Vec::new(), "{damaged}");
        }
    }
}
