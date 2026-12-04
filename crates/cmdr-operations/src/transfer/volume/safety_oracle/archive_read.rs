//! An archive file's entries, as a snapshot holds them: read through the
//! app's own reader (`cmdr_archive::ArchiveVolume`), so a name, a date, or a
//! hidden entry reads exactly as the engine and a person see it, and only
//! once the `zip` crate has read every entry back whole.

use std::io::Read;
use std::sync::Arc;

use cmdr_archive::{ArchiveFormat, ArchiveVolume};
use cmdr_fs::app_path::{AppPath, AppPathBuf, PathFlavor};
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::{InMemoryVolume, Volume};

use super::Node;

/// The entries of the archive at `path` (its file's `bytes`, read off
/// `store`) by inner path, folders included, or `None` when it doesn't read
/// whole: a torn archive, or one the reader refuses.
pub(super) async fn expand(
    store: &Arc<InMemoryVolume>,
    path: &str,
    bytes: &[u8],
    host: &VolumeHost,
) -> Option<Vec<(String, Node)>> {
    if !reads_whole(bytes) {
        return None;
    }
    let root = AppPathBuf::parse(path, PathFlavor::Posix).ok()?;
    let parent = Arc::clone(store) as Arc<dyn Volume>;
    let archive = ArchiveVolume::new_at(parent, root.clone(), ArchiveFormat::Zip, host.clone());
    let mut entries = Vec::new();
    let mut folders = vec![root.as_str().to_owned()];
    while let Some(folder) = folders.pop() {
        let listed = archive.list_directory(app(&folder)?, None).await.ok()?;
        for entry in listed {
            let inner = entry
                .path
                .strip_prefix(root.as_str())?
                .trim_start_matches('/')
                .to_owned();
            if entry.is_directory {
                folders.push(entry.path.clone());
                entries.push((inner, Node::Dir));
            } else {
                let bytes = read_entry(&archive, &entry.path).await?;
                entries.push((
                    inner,
                    Node::File {
                        bytes,
                        modified: entry.modified_at,
                    },
                ));
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Some(entries)
}

/// Whether the `zip` crate parses `bytes` and decompresses every entry.
fn reads_whole(bytes: &[u8]) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else {
        return false;
    };
    (0..zip.len()).all(|at| {
        zip.by_index(at)
            .is_ok_and(|mut entry| std::io::copy(&mut entry.by_ref(), &mut std::io::sink()).is_ok())
    })
}

fn app(path: &str) -> Option<&AppPath> {
    AppPath::from_normalized_as(path, PathFlavor::Posix).ok()
}

async fn read_entry(archive: &ArchiveVolume, path: &str) -> Option<Vec<u8>> {
    let mut stream = archive.open_read_stream(app(path)?).await.ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next_chunk().await {
        bytes.extend_from_slice(&chunk.ok()?);
    }
    Some(bytes)
}
