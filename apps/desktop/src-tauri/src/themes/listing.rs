//! The theme list Settings shows: the house look, the built-ins, and up to [`MAX_FILES`] theme
//! files in the themes folder, each by the `name` in its TOML (with its file name too when two
//! entries share one), and whether it parses clean.

use std::collections::BTreeMap;
use std::path::Path;

use cmdr_theme::{BuiltInTheme, ThemeProblem, ThemeProblemKind, parse_theme};
use serde::{Deserialize, Serialize};

use super::folder::{locate, themes_folder};
use super::read::read_theme_once;
use super::selection::{HOUSE, file_value, is_bare_theme_file_name};

/// The most theme files the list shows; past it, `TooManyFiles` says so.
pub const MAX_FILES: u32 = 200;

/// The theme list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ThemeList {
    /// The house look, then the built-ins, then the files sorted by file name.
    pub entries: Vec<ThemeListEntry>,
    /// About the folder as a whole (`TooManyFiles`).
    pub problems: Vec<ThemeProblem>,
}

/// One theme to pick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ThemeListEntry {
    /// The `theme.active` value that selects it.
    pub value: String,
    pub source: ThemeSource,
    /// The theme's `name`, as its file wrote it. `None` for the house look and for a file with
    /// no `name` (show its file name).
    pub name: Option<String>,
    /// The file's name, for a file theme.
    pub file_name: Option<String>,
    /// Which built-in it is, so the frontend names it in the user's language. `None` for the
    /// house look and files.
    pub built_in: Option<BuiltInTheme>,
    /// Another entry has the same `name`, so show the file name beside it.
    pub show_file_name: bool,
    pub status: ThemeFileStatus,
}

/// Where a theme comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ThemeSource {
    House,
    BuiltIn,
    File,
}

/// Whether a theme reads and parses clean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ThemeFileStatus {
    /// No problems (informational notes, like a reserved key, don't count).
    Clean,
    /// It parses, with problems: picking it shows them.
    Problems,
    /// It doesn't read (empty, too large, not text, …).
    Unreadable,
}

/// Lists the themes `data_dir`'s themes folder holds, after the house look and the built-ins
/// (only those with no data dir). Blocking: it reads every listed file.
pub fn list_themes(data_dir: Option<&Path>) -> ThemeList {
    let mut entries = vec![ThemeListEntry {
        value: HOUSE.to_owned(),
        source: ThemeSource::House,
        name: None,
        file_name: None,
        built_in: None,
        show_file_name: false,
        status: ThemeFileStatus::Clean,
    }];
    entries.extend(BuiltInTheme::ALL.into_iter().map(|theme| {
        let parsed = parse_theme(theme.source());
        ThemeListEntry {
            value: theme.id().to_owned(),
            source: ThemeSource::BuiltIn,
            name: parsed.metadata.name.clone(),
            file_name: None,
            built_in: Some(theme),
            show_file_name: false,
            status: status_of(&parsed.problems),
        }
    }));

    let Some(data_dir) = data_dir else {
        return ThemeList {
            entries,
            problems: Vec::new(),
        };
    };
    let folder = themes_folder(data_dir);
    let mut names = theme_file_names(&folder);
    let mut problems = Vec::new();
    if names.len() > MAX_FILES as usize {
        names.truncate(MAX_FILES as usize);
        problems.push(ThemeProblem {
            at: None,
            kind: ThemeProblemKind::TooManyFiles { max_files: MAX_FILES },
        });
    }
    entries.extend(names.into_iter().map(|file_name| {
        let read = locate(&folder, &file_name)
            .ok()
            .and_then(|path| read_theme_once(&path).ok());
        let (name, status) = match read {
            Some(parsed) => (parsed.metadata.name.clone(), status_of(&parsed.problems)),
            None => (None, ThemeFileStatus::Unreadable),
        };
        ThemeListEntry {
            value: file_value(&file_name),
            source: ThemeSource::File,
            name,
            file_name: Some(file_name),
            built_in: None,
            show_file_name: false,
            status,
        }
    }));
    mark_shared_names(&mut entries);
    ThemeList { entries, problems }
}

/// The `*.toml` names in `folder`, sorted ignoring case. Dotfiles stay out (an editor's or our
/// own temp file). A missing folder lists nothing: it's created on demand.
fn theme_file_names(folder: &Path) -> Vec<String> {
    let Ok(entries) = cmdr_fs::dir_read::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.') && is_bare_theme_file_name(name))
        .collect();
    names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
    names
}

fn status_of(problems: &[ThemeProblem]) -> ThemeFileStatus {
    let real = problems
        .iter()
        .any(|problem| !matches!(problem.kind, ThemeProblemKind::ReservedKey { .. }));
    if real {
        ThemeFileStatus::Problems
    } else {
        ThemeFileStatus::Clean
    }
}

/// Flags every file entry whose `name` another entry shares, so the list can tell them apart.
fn mark_shared_names(entries: &mut [ThemeListEntry]) {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for name in entries.iter().filter_map(|entry| entry.name.clone()) {
        *counts.entry(name).or_default() += 1;
    }
    for entry in entries.iter_mut().filter(|entry| entry.source == ThemeSource::File) {
        entry.show_file_name = entry
            .name
            .as_ref()
            .is_some_and(|name| counts.get(name).is_some_and(|count| *count > 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestDir;
    use crate::themes::folder::FOLDER_NAME;

    fn data_dir_with(files: &[(&str, &str)]) -> TestDir {
        let dir = TestDir::new("themes-listing");
        let folder = dir.join(FOLDER_NAME);
        std::fs::create_dir(&folder).expect("create the themes folder");
        for (name, source) in files {
            std::fs::write(folder.join(name), source).expect("write a theme");
        }
        dir
    }

    fn files(list: &ThemeList) -> Vec<&ThemeListEntry> {
        list.entries
            .iter()
            .filter(|entry| entry.source == ThemeSource::File)
            .collect()
    }

    #[test]
    fn the_house_look_and_built_ins_lead_even_with_no_folder() {
        let dir = TestDir::new("themes-listing-empty");
        let list = list_themes(Some(dir.as_ref()));
        let values: Vec<_> = list.entries.iter().map(|entry| entry.value.as_str()).collect();
        assert_eq!(values, ["cmdr", "retro-blue", "classic-gray"]);
        assert_eq!(list.entries[1].name.as_deref(), Some("Retro blue"));
        let built_ins: Vec<_> = list.entries.iter().map(|entry| entry.built_in).collect();
        assert_eq!(
            built_ins,
            [None, Some(BuiltInTheme::RetroBlue), Some(BuiltInTheme::ClassicGray)]
        );
        assert!(list.entries.iter().all(|entry| entry.status == ThemeFileStatus::Clean));
        assert!(list.problems.is_empty());
    }

    #[test]
    fn files_sort_by_name_with_their_status_and_only_toml_counts() {
        let dir = data_dir_with(&[
            ("b.toml", "name = \"Bee\"\n"),
            ("A.TOML", "name = \"Ay\"\ntext = \"#zzz\"\n"),
            ("empty.toml", ""),
            ("notes.txt", "name = \"Not a theme\"\n"),
            (".blue.toml.cmdr-tmp-1", ""),
            ("reserved.toml", "file-type-image = \"#ff0000\"\n"),
        ]);
        let list = list_themes(Some(dir.as_ref()));
        let files = files(&list);
        let shown: Vec<_> = files
            .iter()
            .map(|entry| (entry.value.as_str(), entry.name.as_deref(), entry.status))
            .collect();
        assert_eq!(
            shown,
            [
                ("file:A.TOML", Some("Ay"), ThemeFileStatus::Problems),
                ("file:b.toml", Some("Bee"), ThemeFileStatus::Clean),
                ("file:empty.toml", None, ThemeFileStatus::Unreadable),
                ("file:reserved.toml", None, ThemeFileStatus::Clean),
            ]
        );
    }

    #[test]
    fn a_shared_name_shows_the_file_name_even_against_a_built_in() {
        let dir = data_dir_with(&[
            ("one.toml", "name = \"Mine\"\n"),
            ("two.toml", "name = \"Mine\"\n"),
            ("three.toml", "name = \"Retro blue\"\n"),
            ("four.toml", "name = \"Unique\"\n"),
        ]);
        let list = list_themes(Some(dir.as_ref()));
        let flags: BTreeMap<_, _> = files(&list)
            .iter()
            .map(|entry| (entry.file_name.clone().unwrap_or_default(), entry.show_file_name))
            .collect();
        assert!(flags["one.toml"]);
        assert!(flags["two.toml"]);
        assert!(flags["three.toml"]);
        assert!(!flags["four.toml"]);
        // The built-in keeps its plain name.
        assert!(!list.entries[1].show_file_name);
    }

    #[test]
    fn past_the_cap_the_list_stops_and_says_so() {
        let dir = TestDir::new("themes-listing-cap");
        let folder = dir.join(FOLDER_NAME);
        std::fs::create_dir(&folder).expect("create the themes folder");
        for i in 0..=MAX_FILES {
            std::fs::write(folder.join(format!("t{i:03}.toml")), "").expect("write");
        }
        let list = list_themes(Some(dir.as_ref()));
        assert_eq!(files(&list).len(), MAX_FILES as usize);
        assert_eq!(
            list.problems,
            [ThemeProblem {
                at: None,
                kind: ThemeProblemKind::TooManyFiles { max_files: MAX_FILES }
            }]
        );
    }
}
