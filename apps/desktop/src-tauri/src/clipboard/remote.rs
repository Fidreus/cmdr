//! Files on a server or a phone (SFTP, WebDAV, S3, NFS, MTP, ADB, and an SMB share kept inside
//! Cmdr) on the system clipboard, in a format of Cmdr's own: no other app can open such a path, so
//! other apps get only the names, as text.
//!
//! - [`carry`]: a pane's rows → the entry's bytes, and the text beside it.
//! - [`read`]: bytes off the clipboard → the entry, or a typed refusal.
//! - [`place`]: the entry → today's volume and app paths, or a typed refusal.
//!
//! ❗ **What [`read`] and [`place`] get is outside input**: any app can write this format. So:
//!
//! - It's sealed with this installation's [`EntryKey`]. [`read`] refuses what another app made up or
//!   changed, and another Cmdr's. ❗ A seal says who wrote it, ❌ not when: an app can put an old entry
//!   back, which is what [`EntryMark`] and `state.rs` tell apart.
//! - It can't spell a local path or a volume at all, seal or no seal: a path is a relative tail (`..`
//!   refused) put under the server or device Rust looks up and held to that volume's root, and the
//!   volume is a keyed digest matched against the volumes the app knows.
//!
//! Pure: the facts are handed in, and the OS half is `platform/`.

use cmdr_agent_tools::place::{VolumeFact, VolumeFacts};
use cmdr_fs::app_path::{AppPath, AppPathBuf, PathKind, RelativeAppPath};
use cmdr_fs::volume::{VolumeId, VolumeScheme};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{ClipboardFilesError, ClipboardIntent};

/// The most an entry may weigh, both ways: about half a million paths.
pub(crate) const MAX_ENTRY_BYTES: usize = 64 * 1024 * 1024;

/// The entry's version. A build that changes [`Stored`]'s meaning raises it, and refuses the rest.
const VERSION: u32 = 1;

/// This installation's key: the entry's seal and its volume's digest are made with it. ❌ No `Debug`.
#[derive(Clone)]
pub(crate) struct EntryKey(String);

impl EntryKey {
    /// The key this installation keeps, made on first use. Blocks on its file then.
    pub(crate) fn of_this_installation() -> Self {
        Self(crate::install_id::clipboard_key())
    }

    #[cfg(test)]
    pub(crate) fn for_test(key: &str) -> Self {
        Self(key.to_string())
    }

    /// The keyed digest of `data` as hex. `label` keeps one use's digest from passing for another's.
    fn digest(&self, label: &[u8], data: &[u8]) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.0.as_bytes()).expect("HMAC takes a key of any length");
        mac.update(label);
        mac.update(data);
        mac.finalize()
            .into_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

/// The hex characters of an entry's seal, which comes before its JSON.
const SEAL_LEN: usize = 64;

/// The entry on the clipboard, as JSON behind its seal. ❗ Every app can read it: ❌ no more than the
/// pane shows, so the volume is [`volume_tag`]'s digest (an id names a phone's serial, a server's
/// account), and the paths leave the `scheme://…/` out (an S3 one names the access key id).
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
/// (`cmdr_fs::volume::ids`), so the digest is as well. ❗ Keyed: an id is made of a host, a port, and
/// a user name by public code, so anyone could check a guess against a plain digest.
fn volume_tag(key: &EntryKey, id: &VolumeId) -> String {
    key.digest(b"volume\0", id.as_str().as_bytes())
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

/// `path` as a row of `volume` names it, under the volume's `root`. ❗ A phone's rows over MTP count
/// from its storage (`/Documents` for `mtp://…/65537/Documents`); any other volume's carry their root.
fn under_its_root(path: AppPathBuf, volume: &VolumeFact, root: &AppPath) -> Option<AppPathBuf> {
    if VolumeScheme::of(volume.id.as_str()) != VolumeScheme::Mtp || path.kind() != PathKind::Posix {
        return Some(path);
    }
    let tail = path.strip_volume_prefix(path.root())?;
    root.join_relative(&tail).ok()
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
    key: &EntryKey,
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
        let path = crate::wire_path::on_volume(row)
            .ok()
            .and_then(|path| under_its_root(path, volume, &root))
            .ok_or(ClipboardFilesError::NothingToCopy)?;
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
    let json = serde_json::to_vec(&Stored {
        version: VERSION,
        nonce: uuid::Uuid::new_v4().simple().to_string(),
        volume: volume_tag(key, &volume.id),
        mode: match intent {
            ClipboardIntent::Copy => Mode::Copy,
            ClipboardIntent::Cut => Mode::Cut,
        },
        paths,
    })
    .map_err(|e| ClipboardFilesError::Unexpected {
        detail: format!("the clipboard entry didn't serialize: {e}"),
    })?;
    let entry = sealed(key, &json);
    if entry.len() > MAX_ENTRY_BYTES {
        return Err(ClipboardFilesError::TooMany);
    }
    Ok(CarriedFiles { entry, names })
}

/// An entry's bytes: the seal over `json`, then `json` itself, so nothing has to be written the same
/// way twice to check it.
fn sealed(key: &EntryKey, json: &[u8]) -> Vec<u8> {
    let mut entry = key.digest(b"seal\0", json).into_bytes();
    entry.extend_from_slice(json);
    entry
}

/// The JSON behind a seal this installation made, or `None` for any other bytes.
fn unsealed<'a>(key: &EntryKey, bytes: &'a [u8]) -> Option<&'a [u8]> {
    let (seal, json) = bytes.split_at_checked(SEAL_LEN)?;
    (seal == key.digest(b"seal\0", json).as_bytes()).then_some(json)
}

/// `bytes` off the clipboard as an entry.
///
/// # Errors
///
/// `UnreadableEntry` for anything but a whole entry of this version that this installation sealed.
/// The reason stays out of the log's line too: serde's words quote the input.
pub(crate) fn read(key: &EntryKey, bytes: &[u8]) -> Result<RemoteEntry, ClipboardFilesError> {
    if bytes.len() > MAX_ENTRY_BYTES {
        return Err(ClipboardFilesError::UnreadableEntry);
    }
    let json = unsealed(key, bytes).ok_or(ClipboardFilesError::UnreadableEntry)?;
    let stored: Stored = serde_json::from_slice(json).map_err(|_| ClipboardFilesError::UnreadableEntry)?;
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
pub(crate) fn place(
    key: &EntryKey,
    facts: &VolumeFacts,
    entry: &RemoteEntry,
) -> Result<PlacedFiles, ClipboardFilesError> {
    let volume = facts
        .volumes
        .iter()
        .find(|volume| volume_tag(key, &volume.id) == entry.volume_tag)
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
