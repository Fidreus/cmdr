//! What both sides held at one moment: every path with its kind and bytes, per
//! volume, and every name classified as the user's, Cmdr's scratch, or a
//! rescue name the engine chose. The step oracle (`step.rs`) compares two of
//! these; it never reads a volume itself, so a hand-built pair judges exactly
//! like a pair taken off real doubles.

use std::collections::BTreeMap;

use cmdr_fs::app_path::{AppPath, PathFlavor};
use cmdr_fs::name_fold::differ_only_in_form;
use cmdr_fs::staging::is_cmdr_scratch_name;
use cmdr_fs::volume::{InMemoryVolume, Volume};

use crate::unique_name::is_recovered_name;

/// One entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    /// A folder.
    Dir,
    /// A file, with its bytes and its modified time (seconds), which the
    /// conditional policies read.
    File {
        /// Every byte the file holds.
        bytes: Vec<u8>,
        /// Its modified time, when the volume reports one.
        modified: Option<u64>,
    },
}

impl Node {
    /// The file's bytes, `None` for a folder.
    pub(crate) fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Dir => None,
            Self::File { bytes, .. } => Some(bytes),
        }
    }
}

/// Whose name a path wears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameClass {
    /// A name a person chose (or would recognize as theirs).
    User,
    /// Cmdr's scratch space somewhere on the path (`cmdr_fs::staging::is_cmdr_scratch_name`:
    /// temps, asides, `.cmdr-deleting` folders). Bytes held only here are the
    /// engine's, which the next transfer into that folder may reap on sight.
    Scratch,
    /// A ` (recovered)` name the engine chose to get committed bytes out of
    /// scratch space (`unique_name.rs`).
    Rescue,
}

/// Classifies `path`: scratch if any component is, else rescue by its leaf.
pub(crate) fn name_class(path: &str) -> NameClass {
    if path.split('/').any(is_cmdr_scratch_name) {
        NameClass::Scratch
    } else if path.rsplit('/').next().is_some_and(is_recovered_name) {
        NameClass::Rescue
    } else {
        NameClass::User
    }
}

/// Whether `path` is `root` or inside it.
pub(crate) fn is_at_or_under(path: &str, root: &str) -> bool {
    path == root || root == "/" || path.strip_prefix(root).is_some_and(|rest| rest.starts_with('/'))
}

/// Every volume's entries at one moment, keyed by the volume's NAME (what a
/// leftover group's `volume_name` says), then by path. The volume's root is
/// implied, never listed.
// DEFAULT-OK: an empty snapshot holds no volume, which claims nothing about any disk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Snapshot {
    volumes: BTreeMap<String, BTreeMap<String, Node>>,
}

impl Snapshot {
    /// An empty snapshot.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Records `node` at `path` on `volume`.
    pub(crate) fn insert(&mut self, volume: &str, path: &str, node: Node) {
        self.volumes
            .entry(volume.to_owned())
            .or_default()
            .insert(path.to_owned(), node);
    }

    /// Records `volume` with no entries, so it counts as taken.
    pub(crate) fn insert_volume(&mut self, volume: &str) {
        self.volumes.entry(volume.to_owned()).or_default();
    }

    /// Takes everything `store` holds, under its name. Read off the store
    /// itself, under every wrapper a test stacks on it, so a snapshot makes no
    /// call a trace or a fault counts.
    pub(crate) async fn add_store(&mut self, store: &InMemoryVolume) {
        let name = store.name().to_owned();
        self.insert_volume(&name);
        for entry in store.held_entries() {
            let node = if entry.is_directory {
                Node::Dir
            } else {
                Node::File {
                    bytes: read_store_file(store, &entry.path).await,
                    modified: entry.modified_at,
                }
            };
            self.insert(&name, &entry.path, node);
        }
    }

    /// The entry at `path` on `volume`.
    pub(crate) fn get(&self, volume: &str, path: &str) -> Option<&Node> {
        self.volumes.get(volume)?.get(path)
    }

    /// The entry `path` names on `volume` as the engine finds it: each
    /// component by its exact bytes, else by the one sibling that differs from
    /// it only in Unicode form, which takes the name (`../DETAILS.md` §
    /// "Look-alike names and new-name spelling"). Answers the stored path.
    pub(crate) fn find(&self, volume: &str, path: &str) -> Option<(String, &Node)> {
        let entries = self.volumes.get(volume)?;
        let mut at = String::new();
        for name in path.split('/').filter(|name| !name.is_empty()) {
            let exact = format!("{at}/{name}");
            if entries.contains_key(&exact) {
                at = exact;
                continue;
            }
            let prefix = format!("{at}/");
            at = entries
                .keys()
                .filter_map(|key| key.strip_prefix(&prefix))
                .find(|child| !child.contains('/') && differ_only_in_form(child, name))
                .map(|child| format!("{prefix}{child}"))?;
        }
        entries.get(&at).map(|node| (at.clone(), node))
    }

    /// Every entry on `volume`, in path order.
    pub(crate) fn entries(&self, volume: &str) -> impl Iterator<Item = (&str, &Node)> {
        self.volumes
            .get(volume)
            .into_iter()
            .flat_map(|entries| entries.iter().map(|(path, node)| (path.as_str(), node)))
    }

    /// Every entry at or under `root` on `volume`, in path order.
    pub(crate) fn under<'a>(&'a self, volume: &'a str, root: &'a str) -> impl Iterator<Item = (&'a str, &'a Node)> {
        self.entries(volume).filter(move |(path, _)| is_at_or_under(path, root))
    }

    /// Every file on every volume: `(volume, path, bytes)`.
    pub(crate) fn files(&self) -> impl Iterator<Item = (&str, &str, &[u8])> {
        self.volumes.iter().flat_map(|(volume, entries)| {
            entries
                .iter()
                .filter_map(move |(path, node)| Some((volume.as_str(), path.as_str(), node.bytes()?)))
        })
    }

    /// A listing of every entry, for a failure message.
    pub(crate) fn listing(&self) -> String {
        let mut out = String::new();
        for (volume, entries) in &self.volumes {
            for (path, node) in entries {
                let kind = match node {
                    Node::Dir => "dir".to_owned(),
                    Node::File { bytes, .. } => format!("{} bytes {:?}", bytes.len(), head(bytes)),
                };
                out.push_str(&format!("\n    {volume}:{path} ({kind})"));
            }
        }
        out
    }
}

/// A file's first bytes, readable: what a failure message names it by (the
/// harness's bytes lead with a unique tag).
pub(crate) fn head(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&bytes[..bytes.len().min(8)]).into_owned()
}

async fn read_store_file(store: &InMemoryVolume, path: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let Ok(app) = AppPath::from_normalized_as(path, PathFlavor::Posix) else {
        return bytes;
    };
    if let Ok(mut stream) = store.open_read_stream(app).await {
        while let Some(Ok(chunk)) = stream.next_chunk().await {
            bytes.extend_from_slice(&chunk);
        }
    }
    bytes
}
