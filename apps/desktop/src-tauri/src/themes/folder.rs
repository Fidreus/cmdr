//! The themes folder (`<data>/themes`) and finding a selected file in it. A selection names a
//! bare file; this module makes sure the path it reads is that file, inside that folder, on
//! canonical paths: both the folder and the file are canonicalized (`dunce`, so Windows' `\\?\`
//! prefix doesn't break the comparison, and macOS' `/tmp` and `/private/tmp` are one folder), and
//! the file's parent must BE the folder. The one way out is a symlink the user placed in the
//! folder: it's followed wherever it points.

use std::io;
use std::path::{Path, PathBuf};

/// The themes folder's name inside the app data dir.
pub const FOLDER_NAME: &str = "themes";

/// The themes folder for `data_dir`. It may not exist: it's created on demand (the starter theme,
/// "Open themes folder"), never at startup.
pub fn themes_folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER_NAME)
}

/// Why a selected name doesn't lead to a readable file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotLocated {
    /// The themes folder doesn't exist.
    FolderMissing,
    /// No entry by that name (a dangling symlink included).
    Missing,
    /// Something by that name, but not a regular file (or not inside the folder).
    NotAFile,
}

/// The path to read for the bare file name `name` in `folder`. Exact name first, then a name that
/// differs only in case (so `Blue.toml` keeps working on a case-sensitive volume after a
/// `settings.json` synced from a Mac whose disk folds case).
pub fn locate(folder: &Path, name: &str) -> Result<PathBuf, NotLocated> {
    let canonical_folder = match dunce::canonicalize(folder) {
        Ok(path) => path,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(NotLocated::FolderMissing),
        Err(_) => return Err(NotLocated::NotAFile),
    };
    if !canonical_folder.is_dir() {
        return Err(NotLocated::FolderMissing);
    }
    let candidate = match folder_entry(&canonical_folder, name) {
        Some(entry) => entry,
        None => return Err(NotLocated::Missing),
    };
    let link = candidate
        .symlink_metadata()
        .map_err(|_| NotLocated::Missing)?
        .file_type()
        .is_symlink();
    let target = match dunce::canonicalize(&candidate) {
        Ok(path) => path,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(NotLocated::Missing),
        Err(_) => return Err(NotLocated::NotAFile),
    };
    // A symlink the user placed in the folder may point anywhere; anything else must sit in it.
    if !link && target.parent() != Some(canonical_folder.as_path()) {
        return Err(NotLocated::NotAFile);
    }
    if !target.is_file() {
        return Err(NotLocated::NotAFile);
    }
    Ok(target)
}

/// The folder entry `name` names, as it exists: the exact name, else the first entry (in listing
/// order) whose name matches ignoring case. macOS and Windows file systems already fold case, so
/// the fallback is for a case-sensitive volume, Linux included: there an exact name always wins,
/// and only a name with no exact match folds.
fn folder_entry(folder: &Path, name: &str) -> Option<PathBuf> {
    let exact = folder.join(name);
    if exact.symlink_metadata().is_ok() {
        return Some(exact);
    }
    let folded = name.to_lowercase();
    cmdr_fs::dir_read::read_dir(folder)
        .ok()?
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|entry| entry.to_lowercase() == folded)
        })
        .map(|entry| entry.path())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestDir;

    fn folder_with(files: &[&str]) -> (TestDir, PathBuf) {
        let dir = TestDir::new("themes-folder");
        let folder = themes_folder(dir.as_ref());
        std::fs::create_dir(&folder).expect("create the themes folder");
        for file in files {
            std::fs::write(folder.join(file), "accent = \"#4b8fe0\"\n").expect("write a theme");
        }
        (dir, folder)
    }

    #[test]
    fn a_file_in_the_folder_is_found_on_its_canonical_path() {
        let (_dir, folder) = folder_with(&["blue.toml"]);
        let found = locate(&folder, "blue.toml").expect("found");
        let canonical = dunce::canonicalize(folder.join("blue.toml")).expect("canonical");
        assert_eq!(found, canonical);
    }

    #[test]
    fn no_folder_no_file_and_a_folder_by_that_name_are_each_told_apart() {
        let dir = TestDir::new("themes-folder-missing");
        assert_eq!(
            locate(&themes_folder(dir.as_ref()), "blue.toml"),
            Err(NotLocated::FolderMissing)
        );
        let (_dir, folder) = folder_with(&[]);
        assert_eq!(locate(&folder, "blue.toml"), Err(NotLocated::Missing));
        std::fs::create_dir(folder.join("dir.toml")).expect("create a folder");
        assert_eq!(locate(&folder, "dir.toml"), Err(NotLocated::NotAFile));
    }

    #[test]
    fn a_name_that_differs_in_case_matches_and_an_exact_one_wins() {
        let (_dir, folder) = folder_with(&["Blue.toml"]);
        let found = locate(&folder, "blue.TOML").expect("found ignoring case");
        assert_eq!(found.file_name().and_then(|n| n.to_str()), Some("Blue.toml"));
        // On a case-sensitive volume both can exist; the exact spelling is the one read.
        std::fs::write(folder.join("blue.toml"), "").expect("write");
        let exact = folder.join("blue.toml");
        if dunce::canonicalize(&exact).ok() != dunce::canonicalize(folder.join("Blue.toml")).ok() {
            assert_eq!(
                locate(&folder, "blue.toml"),
                Ok(dunce::canonicalize(&exact).expect("canonical"))
            );
        }
    }

    #[test]
    fn a_folder_reached_through_a_symlink_still_contains_its_files() {
        // The macOS `/tmp` → `/private/tmp` case, built in a scratch dir on every Unix.
        #[cfg(unix)]
        {
            let (dir, folder) = folder_with(&["blue.toml"]);
            let alias = dir.join("alias");
            std::os::unix::fs::symlink(&folder, &alias).expect("link the folder");
            assert!(locate(&alias, "blue.toml").is_ok());
        }
        // macOS' own `/tmp` spelling, when the machine has it.
        #[cfg(target_os = "macos")]
        {
            let dir = TestDir::new_in("themes-tmp", Path::new("/tmp"));
            let folder = themes_folder(dir.as_ref());
            std::fs::create_dir(&folder).expect("create the themes folder");
            std::fs::write(folder.join("blue.toml"), "").expect("write a theme");
            let found = locate(&folder, "blue.toml").expect("found under /tmp");
            assert!(found.starts_with("/private/tmp"), "{}", found.display());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_the_user_placed_is_followed_in_and_out_of_the_folder() {
        let (dir, folder) = folder_with(&["inside.toml"]);
        let outside = dir.join("outside.toml");
        std::fs::write(&outside, "").expect("write the outside theme");
        std::os::unix::fs::symlink(&outside, folder.join("out.toml")).expect("link out");
        std::os::unix::fs::symlink(folder.join("inside.toml"), folder.join("in.toml")).expect("link in");
        assert_eq!(
            locate(&folder, "out.toml"),
            Ok(dunce::canonicalize(&outside).expect("canonical"))
        );
        assert_eq!(
            locate(&folder, "in.toml"),
            Ok(dunce::canonicalize(folder.join("inside.toml")).expect("canonical"))
        );
        std::os::unix::fs::symlink(dir.as_ref(), folder.join("dir-link.toml")).expect("link a folder");
        assert_eq!(locate(&folder, "dir-link.toml"), Err(NotLocated::NotAFile));
        std::os::unix::fs::symlink(dir.join("gone.toml"), folder.join("dangling.toml")).expect("link");
        assert_eq!(locate(&folder, "dangling.toml"), Err(NotLocated::Missing));
    }

    #[cfg(windows)]
    #[test]
    fn a_verbatim_folder_path_still_contains_its_files() {
        // `std::fs::canonicalize` spells `\\?\C:\…`; `dunce` doesn't, so a folder handed over
        // in either spelling compares equal to its file's parent.
        let (_dir, folder) = folder_with(&["blue.toml"]);
        let verbatim = std::fs::canonicalize(&folder).expect("canonical");
        assert!(verbatim.to_string_lossy().starts_with(r"\\?\"));
        assert!(locate(&verbatim, "blue.toml").is_ok());
        assert!(locate(&folder, "blue.toml").is_ok());
    }
}
