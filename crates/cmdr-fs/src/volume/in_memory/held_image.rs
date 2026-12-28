//! Everything a store holds at one moment ([`HeldImage`]), and a store built holding it. What a
//! simulated crash of the app needs: the volume lives on in a store of its own, which nothing that
//! still runs against the first one can reach.

use std::collections::HashMap;

use super::{InMemoryContent, InMemoryEntry, InMemoryVolume, slash};
use crate::app_path::{AppPath, AppPathBuf};
use crate::ignore_poison::RwLockIgnorePoison;
use crate::volume::VolumeError;

/// Every entry of a store at one moment: its bytes, dates, identity, and what it wears. The store's
/// knobs aren't in it.
#[derive(Clone)]
pub struct HeldImage {
    entries: HashMap<AppPathBuf, InMemoryEntry>,
}

impl InMemoryVolume {
    /// What this store holds now, taken under one lock.
    pub fn image(&self) -> HeldImage {
        HeldImage {
            entries: self.entries.read_ignore_poison().clone(),
        }
    }

    /// This store holding exactly `image`, whatever it held before.
    pub fn holding(self, image: &HeldImage) -> Self {
        *self.entries.write_ignore_poison() = image.entries.clone();
        self
    }
}

impl HeldImage {
    /// Whether `other` holds the same entries: the same names, nodes, dates, and stored bytes. A
    /// file rewritten with equal bytes counts as another.
    pub fn is_same_as(&self, other: &Self) -> bool {
        self.entries.len() == other.entries.len()
            && self.entries.iter().all(|(path, held)| {
                other.entries.get(path).is_some_and(|now| {
                    let bytes = match (&held.content, &now.content) {
                        (None, None) => true,
                        (Some(held), Some(now)) => held.is_same_as(now),
                        _ => false,
                    };
                    bytes
                        && held.node == now.node
                        && held.saves == now.saves
                        && held.metadata.modified_at == now.metadata.modified_at
                })
            })
    }

    /// Whether there's an entry at `path`.
    pub fn holds(&self, path: &AppPath) -> bool {
        self.entries.contains_key(path)
    }

    /// Whether there's a file at `path` that `earlier` didn't have there.
    pub fn has_a_new_file_at(&self, earlier: &Self, path: &AppPath) -> bool {
        self.entries.get(path).is_some_and(|now| {
            let is_the_same = |then: &InMemoryEntry| then.node == now.node && then.saves == now.saves;
            !now.metadata.is_directory && !earlier.entries.get(path).is_some_and(is_the_same)
        })
    }

    /// The paths `earlier` held and this doesn't, sorted.
    pub fn gone_since(&self, earlier: &Self) -> Vec<AppPathBuf> {
        let mut gone: Vec<AppPathBuf> = earlier
            .entries
            .keys()
            .filter(|path| !self.entries.contains_key(*path))
            .cloned()
            .collect();
        gone.sort_by(|a, b| a.wire().cmp(&b.wire()));
        gone
    }

    /// This image with `earlier`'s entry at `path` still there.
    pub fn still_holding(mut self, earlier: &Self, path: &AppPath) -> Self {
        if let Some(held) = earlier.entries.get(path) {
            self.entries.insert(path.to_owned(), held.clone());
        }
        self
    }

    /// This image with the file at `path` holding `bytes`, as a write over it that was cut off leaves
    /// it. `None` where no file is there.
    pub fn with_file_overwritten(&self, path: &AppPath, bytes: Vec<u8>) -> Option<Self> {
        let held = self.entries.get(path)?;
        if held.metadata.is_directory {
            return None;
        }
        let content = InMemoryContent::bytes(bytes);
        let mut entry = held.clone();
        entry.metadata.size = Some(content.len());
        entry.content = Some(content);
        entry.saves += 1;
        let mut image = self.clone();
        image.entries.insert(path.to_owned(), entry);
        Some(image)
    }

    /// This image with a file holding `bytes` at `path`, a free name in a folder it holds. `None`
    /// where the name is taken or the folder isn't there.
    pub fn with_file(&self, path: &AppPath, bytes: Vec<u8>) -> Option<Self> {
        let parent = InMemoryVolume::parent_of(path);
        let has_folder = *parent == *slash() || self.entries.get(parent).is_some_and(|e| e.metadata.is_directory);
        if self.holds(path) || !has_folder {
            return None;
        }
        let mut image = self.clone();
        let content = InMemoryContent::bytes(bytes);
        let row: Result<_, VolumeError> = super::listed_row(path, false, false);
        let metadata = crate::entry::FileEntry {
            size: Some(content.len()),
            permissions: 0o644,
            ..row.ok()?
        };
        image
            .entries
            .insert(path.to_owned(), InMemoryEntry::new(metadata, Some(content)));
        Some(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_path;
    use crate::volume::Volume;

    /// ❗ What the first store does after the image was taken never reaches a store built from it,
    /// a write that was open at that moment included.
    #[tokio::test]
    async fn a_store_built_from_an_image_hears_nothing_of_the_first_one() {
        let first = InMemoryVolume::new("test_side_a");
        first.create_directory(app_path!("/album")).await.expect("folder");
        first
            .create_file(app_path!("/album/one.bin"), b"one")
            .await
            .expect("file");
        let image = first.image();

        let second = InMemoryVolume::new("test_side_a").holding(&image);
        first
            .create_file(app_path!("/album/two.bin"), b"two")
            .await
            .expect("file");
        first.delete(app_path!("/album/one.bin")).await.expect("delete");

        assert!(second.image().is_same_as(&image));
        assert!(first.image().has_a_new_file_at(&image, app_path!("/album/two.bin")));
        assert!(!second.image().has_a_new_file_at(&image, app_path!("/album/one.bin")));
        assert!(!first.image().is_same_as(&image));
        assert_eq!(
            first.image().gone_since(&image),
            [app_path!("/album/one.bin").to_owned()]
        );
        assert!(second.exists(app_path!("/album/one.bin")).await);
        assert!(!second.exists(app_path!("/album/two.bin")).await);
    }

    #[tokio::test]
    async fn an_image_takes_a_file_only_at_a_free_name_in_a_folder_it_holds() {
        let store = InMemoryVolume::new("test_side_a");
        store.create_file(app_path!("/one.bin"), b"one").await.expect("file");
        let image = store.image();

        assert!(image.with_file(app_path!("/one.bin"), b"x".to_vec()).is_none());
        assert!(image.with_file(app_path!("/no/one.bin"), b"x".to_vec()).is_none());
        let with = image
            .with_file(app_path!("/two.bin"), b"x".to_vec())
            .expect("a free name");
        assert!(image.gone_since(&with).len() == 1 && with.gone_since(&image).is_empty());
        assert!(
            image
                .with_file_overwritten(app_path!("/two.bin"), b"x".to_vec())
                .is_none()
        );
        let over = image.with_file_overwritten(app_path!("/one.bin"), b"x".to_vec());
        let over = over.expect("a file");
        assert!(over.has_a_new_file_at(&image, app_path!("/one.bin")) && over.gone_since(&image).is_empty());
        assert!(with.holds(app_path!("/two.bin")) && !image.holds(app_path!("/two.bin")));
    }
}
