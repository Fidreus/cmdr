//! Files on a server or a phone (SFTP, WebDAV, S3, NFS, MTP, ADB, and an SMB share kept inside
//! Cmdr) on the system clipboard, in a format of Cmdr's own: no other app can open such a path, so
//! other apps get only the names, as text.
//!
//! - [`carry`]: a pane's rows → the entry's bytes, and the text beside it.
//! - [`read`]: bytes off the clipboard → the entry, or a typed refusal.
//! - [`place`]: the entry → today's volume and app paths, or a typed refusal.
//!
//! ❗ **What [`read`] and [`place`] get is outside input**: any app can write this format. So the
//! entry can't spell a local path or a volume at all: a path is a relative tail (`..` refused) put
//! under the server or device Rust looks up and held to that volume's root, and the volume is a
//! digest matched against the volumes the app knows. Nothing in the entry says who wrote it; [`EntryMark`] and `state.rs` answer that.
//!
//! Pure: the facts are handed in, and the OS half is `platform/`.

use cmdr_agent_tools::place::{VolumeFact, VolumeFacts};
use cmdr_fs::app_path::{AppPath, AppPathBuf, PathKind, RelativeAppPath};
use cmdr_fs::volume::{VolumeId, VolumeScheme};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{ClipboardFilesError, ClipboardIntent};

/// The most an entry may weigh, both ways: about half a million paths.
pub(crate) const MAX_ENTRY_BYTES: usize = 64 * 1024 * 1024;

/// The entry's version. A build that changes [`Stored`]'s meaning raises it, and refuses the rest.
const VERSION: u32 = 1;

/// The entry on the clipboard, as JSON. ❗ Every app can read it: ❌ no more than the pane shows, so
/// the volume is [`volume_tag`]'s digest (an id names a phone's serial, a server's account), and the
/// paths leave the `scheme://…/` out (an S3 one names the access key id).
///
/// ❗ The paths count from there, ❌ not from the volume's own root: that one moves under the same id
/// when a person edits a server's folder, and the same tail would then name another file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Stored {
    version: u32,
    /// Random, so two copies of the same files are two entries ([`EntryMark`]).
    nonce: String,
    volume: String,
    mode: Mode,
    paths: Vec<String>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Mode {
    Copy,
    Cut,
}

/// An entry read off the clipboard: well formed, and not yet placed. ❌ No `Debug`: its paths stay
/// out of the log.
pub(crate) struct RemoteEntry {
    volume_tag: String,
    /// Whether a paste copies or moves.
    pub(crate) intent: ClipboardIntent,
    paths: Vec<String>,
}

/// Which entry this is: a digest of its bytes, which the nonce makes one of a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EntryMark([u8; 32]);

impl EntryMark {
    /// The mark of the entry `bytes` spell.
    pub(crate) fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }
}

/// What a copy or cut puts on the clipboard.
#[derive(Clone)]
pub(crate) struct CarriedFiles {
    /// The entry, for Cmdr.
    pub(crate) entry: Vec<u8>,
    /// The files' names, for every other app.
    pub(crate) names: Vec<String>,
}

/// An entry's files, where they are now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PlacedFiles {
    pub(crate) volume_id: VolumeId,
    /// App paths under the volume's root, in the entry's order.
    pub(crate) paths: Vec<String>,
}

/// The digest an entry names `id`'s volume by. The id is the volume's stable identity
/// (`cmdr_fs::volume::ids`), so the digest is as well.
fn volume_tag(id: &VolumeId) -> String {
    let mut hasher = Sha256::new();
    // So the digest of an id here is one nothing else computes.
    hasher.update(b"cmdr clipboard volume\0");
    hasher.update(id.as_str().as_bytes());
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The root of a volume whose files travel as an entry, or `None` for one that has no part in it.
/// Two halves: the kind, and a root no other app can open. ❗ The second is what keeps a local path
/// out: an SMB share's id is the same whether Cmdr reads it directly or the OS mounted it.
fn entry_root(volume: &VolumeFact) -> Option<AppPathBuf> {
    match VolumeScheme::of(volume.id.as_str()) {
        VolumeScheme::Sftp
        | VolumeScheme::Webdav
        | VolumeScheme::S3
        | VolumeScheme::Nfs
        | VolumeScheme::Mtp
        | VolumeScheme::Adb
        | VolumeScheme::Smb => {}
        VolumeScheme::Root
        | VolumeScheme::Local
        | VolumeScheme::Path
        | VolumeScheme::Cloud
        | VolumeScheme::Favorite
        | VolumeScheme::Unknown => return None,
    }
    let root = crate::wire_path::read_on_volume(&volume.root).ok()?;
    matches!(root.kind(), PathKind::Scheme).then_some(root)
}

/// Whether `path` is a file or folder on the volume rooted at `root`, ❌ not the root itself.
fn is_below(path: &AppPath, root: &AppPath) -> bool {
    path.strip_volume_prefix(root).is_some_and(|tail| !tail.is_empty())
}

/// `rows` of the volume `volume_id` as what goes on the clipboard. All of them or none: a subset
/// would sit there under a toast saying the copy happened.
///
/// # Errors
///
/// `SourceNotConnected` for a volume the app doesn't know (a phone unplugged under its search
/// results), `NothingToCopy` for rows that aren't files on such a volume, `TooMany` past
/// [`MAX_ENTRY_BYTES`].
pub(crate) fn carry(
    facts: &VolumeFacts,
    volume_id: &VolumeId,
    rows: &[String],
    intent: ClipboardIntent,
) -> Result<CarriedFiles, ClipboardFilesError> {
    let volume = facts
        .get(volume_id.as_str())
        .ok_or(ClipboardFilesError::SourceNotConnected { name: None })?;
    let root = entry_root(volume).ok_or(ClipboardFilesError::NothingToCopy)?;
    if rows.is_empty() {
        return Err(ClipboardFilesError::NothingToCopy);
    }
    let mut paths = Vec::with_capacity(rows.len());
    let mut names = Vec::with_capacity(rows.len());
    for row in rows {
        let path = crate::wire_path::on_volume(row).map_err(|_| ClipboardFilesError::NothingToCopy)?;
        if !is_below(&path, &root) {
            return Err(ClipboardFilesError::NothingToCopy);
        }
        let tail = path
            .strip_volume_prefix(root.root())
            .ok_or(ClipboardFilesError::NothingToCopy)?;
        paths.push(tail.wire().into_owned());
        // As the pane shows it, so without a phone's pick of one of two same-named files.
        names.push(path.shown().rsplit('/').next().unwrap_or_default().to_string());
    }
    let entry = serde_json::to_vec(&Stored {
        version: VERSION,
        nonce: uuid::Uuid::new_v4().simple().to_string(),
        volume: volume_tag(&volume.id),
        mode: match intent {
            ClipboardIntent::Copy => Mode::Copy,
            ClipboardIntent::Cut => Mode::Cut,
        },
        paths,
    })
    .map_err(|e| ClipboardFilesError::Unexpected {
        detail: format!("the clipboard entry didn't serialize: {e}"),
    })?;
    if entry.len() > MAX_ENTRY_BYTES {
        return Err(ClipboardFilesError::TooMany);
    }
    Ok(CarriedFiles { entry, names })
}

/// `bytes` off the clipboard as an entry.
///
/// # Errors
///
/// `UnreadableEntry` for anything but a whole entry of this version. The reason stays out of the
/// log's line too: serde's words quote the input.
pub(crate) fn read(bytes: &[u8]) -> Result<RemoteEntry, ClipboardFilesError> {
    if bytes.len() > MAX_ENTRY_BYTES {
        return Err(ClipboardFilesError::UnreadableEntry);
    }
    let stored: Stored = serde_json::from_slice(bytes).map_err(|_| ClipboardFilesError::UnreadableEntry)?;
    if stored.version != VERSION || stored.paths.is_empty() {
        return Err(ClipboardFilesError::UnreadableEntry);
    }
    Ok(RemoteEntry {
        volume_tag: stored.volume,
        intent: match stored.mode {
            Mode::Copy => ClipboardIntent::Copy,
            Mode::Cut => ClipboardIntent::Cut,
        },
        paths: stored.paths,
    })
}

/// Where the entry's files are now: its volume by the id it has today, and its paths on it.
///
/// # Errors
///
/// `SourceNotConnected` for a volume that isn't connected (named when the app knows it), and
/// `UnreadableEntry` for one whose files don't travel this way, or a path that's no plain tail or
/// isn't below the volume's root (another folder of the same server, which no pane opens): one bad
/// path refuses the whole entry, ❌ never a subset.
pub(crate) fn place(facts: &VolumeFacts, entry: &RemoteEntry) -> Result<PlacedFiles, ClipboardFilesError> {
    let volume = facts
        .volumes
        .iter()
        .find(|volume| volume_tag(&volume.id) == entry.volume_tag)
        .ok_or(ClipboardFilesError::SourceNotConnected { name: None })?;
    let root = entry_root(volume).ok_or(ClipboardFilesError::UnreadableEntry)?;
    if !volume.live {
        return Err(ClipboardFilesError::SourceNotConnected {
            name: Some(volume.name.clone()),
        });
    }
    let paths = entry
        .paths
        .iter()
        .map(|text| {
            let path = root.root().join_relative(RelativeAppPath::new(text).ok()?).ok()?;
            is_below(&path, &root).then(|| path.wire().into_owned())
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(ClipboardFilesError::UnreadableEntry)?;
    Ok(PlacedFiles {
        volume_id: volume.id.clone(),
        paths,
    })
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod tests;
