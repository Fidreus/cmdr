//! Where each path of a native transfer lands: under its top-level source's
//! landing, `<destination>/<the leaf that source lands as>`, keyed on the SOURCE
//! path. Two sources sharing an original name but named apart therefore never
//! meet: each walks into its own landing (#1380).

use std::path::{Path, PathBuf};

use crate::state::FileInfo;
use crate::types::TransferLeaves;

/// Each top-level source paired with where it lands. Built once per run, before
/// the walk, so every per-file and per-folder path below a source is born at its
/// final name: staging, the journal, durability, and rollback all see the
/// requested paths, and the conflict and self-collision checks meet the renamed
/// path, ❌ never a bystander holding the source's own name.
pub(in crate::transfer) struct Landings {
    roots: Vec<(PathBuf, PathBuf)>,
}

impl Landings {
    /// `destination` joined with each source's leaf ([`TransferLeaves::leaf_of`]).
    /// A source with no final component lands nowhere, as no route transfers it by name.
    pub(in crate::transfer) fn new(sources: &[PathBuf], destination: &Path, leaves: &TransferLeaves) -> Self {
        let roots = sources
            .iter()
            .filter_map(|source| {
                let leaf = leaves.leaf_of(source)?;
                Some((source.clone(), destination.join(leaf)))
            })
            .collect();
        Self { roots }
    }

    /// Where the top-level `source` itself lands.
    pub(in crate::transfer) fn root_of(&self, source: &Path) -> Option<&Path> {
        self.roots
            .iter()
            .find(|(candidate, _)| candidate == source)
            .map(|(_, landing)| landing.as_path())
    }

    /// Where `path` (a source, or anything the scan found under one) lands: the
    /// deepest source holding it, rebased onto that source's landing. `None` when
    /// no source holds it, which the scan over these sources never produces.
    pub(in crate::transfer) fn of(&self, path: &Path) -> Option<PathBuf> {
        let (source, landing) = self
            .roots
            .iter()
            .filter(|(source, _)| path.starts_with(source))
            .max_by_key(|(source, _)| source.as_os_str().len())?;
        let rest = path.strip_prefix(source).ok()?;
        // `join("")` would add a trailing separator to a file's own landing.
        Some(if rest.as_os_str().is_empty() {
            landing.clone()
        } else {
            landing.join(rest)
        })
    }

    /// Where a scanned file lands: [`Self::of`], else the scan's own layout under
    /// `destination` (a cached file list that isn't under these sources, which the
    /// walk then meets as the failure it is).
    pub(in crate::transfer) fn file(&self, file: &FileInfo, destination: &Path) -> PathBuf {
        self.of(&file.path).unwrap_or_else(|| file.dest_path(destination))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_sharing_a_name_land_under_their_own_leaves() {
        let (one, two) = (PathBuf::from("/src/one/scans"), PathBuf::from("/src/two/scans"));
        let leaves = TransferLeaves::per_source([(one.clone(), "2026-01 scans".to_string())]);
        let landings = Landings::new(&[one.clone(), two.clone()], Path::new("/dst"), &leaves);

        assert_eq!(landings.of(&one), Some(PathBuf::from("/dst/2026-01 scans")));
        assert_eq!(
            landings.of(&one.join("sub/page.png")),
            Some(PathBuf::from("/dst/2026-01 scans/sub/page.png"))
        );
        assert_eq!(
            landings.of(&two.join("page.png")),
            Some(PathBuf::from("/dst/scans/page.png"))
        );
        assert_eq!(landings.root_of(&two), Some(Path::new("/dst/scans")));
        assert_eq!(landings.of(Path::new("/elsewhere/page.png")), None);
    }

    /// A name that merely starts like a source's isn't under it.
    #[test]
    fn a_sibling_with_a_longer_name_is_not_under_a_source() {
        let landings = Landings::new(
            &[PathBuf::from("/src/scan")],
            Path::new("/dst"),
            &TransferLeaves::default(),
        );
        assert_eq!(landings.of(Path::new("/src/scans/page.png")), None);
    }
}
