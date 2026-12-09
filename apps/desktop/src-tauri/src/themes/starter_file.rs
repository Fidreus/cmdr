//! "Create starter theme": writes `cmdr_theme::starter_theme` at the painting theme's values to a
//! new file in the themes folder (`my-theme.toml`, then `my-theme-2.toml`, …), creating the folder
//! on demand. Never over an existing file: the text goes to a temp sibling first, then a hard link
//! claims the name, which fails rather than replace anything there.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use cmdr_theme::{ResolvedTheme, starter_theme};

use super::folder::themes_folder;

/// The starter file's name stem.
const STEM: &str = "my-theme";
/// How many numbered names to try before giving up.
const MAX_TRIES: u32 = 1000;

/// Writes the starter for `theme` (`None`: the house look) into `data_dir`'s themes folder and
/// returns its path. Blocking.
pub fn create_starter(data_dir: &Path, theme: Option<&ResolvedTheme>) -> io::Result<PathBuf> {
    let folder = themes_folder(data_dir);
    std::fs::create_dir_all(&folder)?;
    let text = starter_theme(theme);
    for n in 1..=MAX_TRIES {
        let name = if n == 1 {
            format!("{STEM}.toml")
        } else {
            format!("{STEM}-{n}.toml")
        };
        let target = folder.join(&name);
        if target.symlink_metadata().is_ok() {
            continue;
        }
        match write_new(&target, text.as_bytes()) {
            Ok(()) => return Ok(target),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "every starter theme name is taken",
    ))
}

/// Writes `contents` to `target` whole or not at all, failing with `AlreadyExists` if anything
/// took the name meanwhile.
fn write_new(target: &Path, contents: &[u8]) -> io::Result<()> {
    let temp = cmdr_fs::staging::temp_sibling_path(target);
    let written = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        match std::fs::hard_link(&temp, target) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {
                // A file system with no hard links: claim the name with an exclusive create,
                // which still can't replace anything.
                let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(target)?;
                file.write_all(contents)?;
                file.sync_all()
            }
            linked => linked,
        }
    })();
    let _ = std::fs::remove_file(&temp); // best effort: the outcome that matters is the target's
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestDir;
    use cmdr_theme::{ThemePayload, parse_theme};

    #[test]
    fn the_starter_lands_in_a_new_folder_and_parses_back_clean() {
        let dir = TestDir::new("themes-starter");
        let path = create_starter(dir.as_ref(), None).expect("writes");
        assert_eq!(path, themes_folder(dir.as_ref()).join("my-theme.toml"));
        let text = std::fs::read_to_string(&path).expect("reads");
        assert!(text.starts_with("#:schema "));
        assert!(parse_theme(&text).problems.is_empty());
        // Nothing but the theme in the folder: the temp is gone.
        let count = cmdr_fs::dir_read::read_dir(themes_folder(dir.as_ref()))
            .expect("lists")
            .count();
        assert_eq!(count, 1);
    }

    #[test]
    fn the_next_starter_takes_the_next_free_name_and_never_overwrites() {
        let dir = TestDir::new("themes-starter-names");
        let folder = themes_folder(dir.as_ref());
        std::fs::create_dir(&folder).expect("create the themes folder");
        std::fs::write(folder.join("my-theme.toml"), "keep me").expect("write");
        let retro = ResolvedTheme::from(&parse_theme(cmdr_theme::BuiltInTheme::RetroBlue.source()));
        let path = create_starter(dir.as_ref(), Some(&retro)).expect("writes");
        assert_eq!(path, folder.join("my-theme-2.toml"));
        assert_eq!(
            std::fs::read_to_string(folder.join("my-theme.toml")).expect("reads"),
            "keep me"
        );
        // The starter holds the painting theme's values.
        let written = ThemePayload::from(&parse_theme(&std::fs::read_to_string(&path).expect("reads")));
        assert_eq!(written.dark, ThemePayload::from(&retro).dark);
        assert_eq!(
            create_starter(dir.as_ref(), None).expect("writes"),
            folder.join("my-theme-3.toml")
        );
    }

    #[test]
    fn a_name_taken_meanwhile_is_refused_not_replaced() {
        let dir = TestDir::new("themes-starter-race");
        let target = dir.join("taken.toml");
        std::fs::write(&target, "theirs").expect("write");
        let refused = write_new(&target, b"ours");
        assert_eq!(refused.map_err(|e| e.kind()), Err(io::ErrorKind::AlreadyExists));
        assert_eq!(std::fs::read_to_string(&target).expect("reads"), "theirs");
    }
}
