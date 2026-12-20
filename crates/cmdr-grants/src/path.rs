//! The one shape a path takes before any scope judges it.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A path a scope may judge: absolute, with only normal names after the root (no `..`, no empty path, no
/// doubled or trailing separators, no `.`). Built only through [`PhysicalPath::new`], so a rule or a place that isn't in this
/// shape can't exist: an empty root can't mean "the whole volume", and `~/Documents/../Library` can't hide a
/// carve-out behind a name that matches.
///
/// **A local path is the realpath spelling**: the on-disk case and form, links followed, as `realpath` returns it.
/// The scope's folding is a safety net for ordinary case and form differences, not a way to name a place: APFS opens
/// `Documentſ` as `Documents`, so a caller that hands in the agent's spelling instead of the resolved one asks the
/// scope the wrong question. A scheme volume's path (SFTP, WebDAV, S3, SMB direct) is the server's, canonicalized
/// by the caller (no `..`: the server would resolve it).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PhysicalPath(PathBuf);

/// Why a path isn't a [`PhysicalPath`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathRefused {
    /// No path at all.
    Empty,
    /// Not rooted: it means something different from every place.
    Relative,
    /// A `..` or `.` component: only the OS resolves them, so the scope can't.
    NotCanonical,
}

impl PhysicalPath {
    /// `path` in canonical shape, or why it can't be. Redundant separators are dropped.
    pub fn new(path: impl AsRef<Path>) -> Result<PhysicalPath, PathRefused> {
        let path = path.as_ref();
        if path.as_os_str().is_empty() {
            return Err(PathRefused::Empty);
        }
        if !path.is_absolute() && !path.has_root() {
            return Err(PathRefused::Relative);
        }
        if path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        {
            return Err(PathRefused::NotCanonical);
        }
        Ok(PhysicalPath(path.components().collect()))
    }

    /// The path.
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// How many normal names it has: zero for a bare root.
    pub fn depth(&self) -> usize {
        self.0
            .components()
            .filter(|part| matches!(part, Component::Normal(_)))
            .count()
    }

    /// Whether it's a bare root (`/`, `C:\`): fine for a scheme volume's root, never for Home or a boot-volume pick.
    pub fn is_root(&self) -> bool {
        self.depth() == 0
    }
}

impl Serialize for PhysicalPath {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0.to_str() {
            Some(text) => serializer.serialize_str(text),
            None => Err(serde::ser::Error::custom("a grant can't hold a path that isn't text")),
        }
    }
}

impl<'de> Deserialize<'de> for PhysicalPath {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        PhysicalPath::new(&text)
            .map_err(|refused| serde::de::Error::custom(format!("not a physical path: {refused:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_rooted_path_with_normal_names_is_a_place() {
        assert_eq!(PhysicalPath::new(""), Err(PathRefused::Empty));
        assert_eq!(PhysicalPath::new("Users/test_user_1"), Err(PathRefused::Relative));
        assert_eq!(PhysicalPath::new("./a"), Err(PathRefused::Relative));
        assert_eq!(
            PhysicalPath::new("/Users/test_user_1/Documents/../Library"),
            Err(PathRefused::NotCanonical)
        );
        // An interior `.` is the same place; `components` drops it.
        assert_eq!(PhysicalPath::new("/a/./b").unwrap().as_path(), Path::new("/a/b"));
        assert_eq!(PhysicalPath::new("/.."), Err(PathRefused::NotCanonical));
    }

    #[test]
    fn redundant_separators_are_dropped_and_depth_counts_names() {
        let path = PhysicalPath::new("//a//b/").unwrap();
        assert_eq!(path.as_path(), Path::new("/a/b"));
        assert_eq!(path.depth(), 2);
        assert!(PhysicalPath::new("/").unwrap().is_root());
        assert!(!path.is_root());
    }

    #[test]
    fn a_stored_path_round_trips_and_a_bad_one_fails_to_load() {
        let path = PhysicalPath::new("/a/b").unwrap();
        assert_eq!(
            serde_json::from_str::<PhysicalPath>(&serde_json::to_string(&path).unwrap()).unwrap(),
            path
        );
        for bad in ["\"\"", "\"a/b\"", "\"/a/../b\""] {
            assert!(serde_json::from_str::<PhysicalPath>(bad).is_err(), "{bad}");
        }
    }
}
