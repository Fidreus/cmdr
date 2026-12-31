//! How a batch of files looks now, by one stretch of its folder's listing: what the delete after
//! "Move into the archive" asks right before each batch goes.
//!
//! The whole listing would answer too, but a folder of n thousand files is asked about n times, and
//! its first page would be as old as the listing is long by the time the batch goes. `start-after`
//! begins at the batch's first key, and the ask ends at its last. ❌ Never a HEAD per file: a
//! thousand requests, and a HEAD's date is another one (`query.rs`).

use std::collections::BTreeMap;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::VolumeError;

use super::S3Volume;
use super::listing::Child;
use super::paths::{Holder, Target, target_of};
use super::query::body_error;
use crate::ops::{self, ListObjectsParams};
use crate::xml::parse_list_objects;

/// How many keys to ask for when one file is asked about.
const ONE_FILE_PAGE: u32 = 10;

impl S3Volume {
    /// `Volume::list_files_again`. A file whose path means a folder by now has no row.
    pub(super) async fn list_files_again_impl(
        &self,
        dir: &AppPath,
        files: &[AppPathBuf],
    ) -> Result<Vec<FileEntry>, VolumeError> {
        let remote = self.to_remote_path(dir)?;
        let (bucket, prefix) = match target_of(&remote) {
            // The account root lists buckets, and holds no file.
            Target::Account => return Ok(Vec::new()),
            Target::Bucket(bucket) => (bucket, String::new()),
            Target::Key { bucket, key } => (bucket, format!("{key}/")),
        };
        let client = self.clone_client().await?;
        // The name each file's row shows, by its key as the provider spells it: in key order, which
        // is the order it lists them in.
        let mut asked: BTreeMap<String, String> = BTreeMap::new();
        for file in files {
            let resolved = self.resolve(file)?;
            if let (Target::Key { key, .. }, Some(name)) = (target_of(&resolved.remote), file.file_name())
                && resolved.holder != Holder::Folder
            {
                asked.insert(
                    client.profile().normalize_key(key).into_owned(),
                    name.wire().into_owned(),
                );
            }
        }
        let (Some(first), Some(last)) = (asked.keys().next().cloned(), asked.keys().next_back().cloned()) else {
            return Ok(Vec::new());
        };
        let start_after = just_before(&first);
        let mut rows = Vec::with_capacity(asked.len());
        let mut token: Option<String> = None;
        loop {
            let params = ListObjectsParams {
                prefix: &prefix,
                delimiter: Some("/"),
                continuation_token: token.as_deref(),
                start_after: start_after.as_deref().filter(|_| token.is_none()),
                // One file's row, ❌ not the thousand after it. A key between makes it one more page.
                max_keys: (files.len() == 1).then_some(ONE_FILE_PAGE),
            };
            let request = ops::list_objects(client.profile(), bucket, &params)
                .map_err(|_| VolumeError::NotFound(remote.clone()))?;
            let answer = self.ask(&client, request, &remote).await?;
            let page = parse_list_objects(&answer.text()).map_err(|e| body_error(&e, &remote))?;
            // Past the last one asked about, there's nothing left to learn.
            let past = |key: &String| *key >= last;
            let done = page.objects.iter().any(|object| past(&object.key)) || page.prefixes.iter().any(past);
            for object in page.objects {
                let Some(name) = asked.remove(&object.key) else {
                    continue;
                };
                let child = Child::Object {
                    name,
                    size: object.size,
                    modified: object.last_modified,
                    archived: object.storage_class.is_archived(),
                    beside_folder: false,
                };
                rows.extend(self.child_entry(&remote, child));
            }
            token = page.next_continuation_token.filter(|_| page.is_truncated);
            if done || asked.is_empty() || token.is_none() {
                return Ok(rows);
            }
        }
    }
}

/// A key that sorts before `key` with next to nothing between them, since `start-after` leaves out
/// the key it names. `None` when there's no such text to send.
///
/// Anything that sorts before `key` is right. The closer it is, the fewer keys nobody asked about
/// come along.
fn just_before(key: &str) -> Option<String> {
    let mut chars = key.chars();
    let last = chars.next_back()?;
    let mut before = chars.as_str().to_string();
    // The one below a surrogate gap is on its other side. No control characters: a key can hold one,
    // but a server may refuse it.
    let below = match last {
        '\u{e000}' => Some('\u{d7ff}'),
        last => char::from_u32(u32::from(last).saturating_sub(1)),
    };
    before.extend(below.filter(|below| !below.is_control()));
    (!before.is_empty()).then_some(before)
}

#[cfg(test)]
mod tests {
    use super::just_before;

    #[test]
    fn the_key_to_start_after_always_sorts_before_the_first_one() {
        for (key, before) in [
            ("docs/f1000.txt", Some("docs/f1000.txs")),
            ("docs/a", Some("docs/`")),
            // The character below is a control character.
            ("docs/ ", Some("docs/")),
            ("docs/\u{e000}", Some("docs/\u{d7ff}")),
            ("docs/\u{10000}", Some("docs/\u{ffff}")),
            ("\u{1}", None),
        ] {
            let start = just_before(key);
            assert_eq!(start.as_deref(), before, "{key:?}");
            assert!(start.is_none_or(|start| start.as_str() < key), "{key:?}");
        }
    }
}
