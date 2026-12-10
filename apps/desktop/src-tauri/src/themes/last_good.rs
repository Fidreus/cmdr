//! The last good theme: the newest merge that applied for the CURRENT selection. A broken save
//! never unpaints: keys that fail keep their last good value, the keys that parse apply over it,
//! and a file that can't be read at all keeps the whole last good theme. Persisted beside the
//! settings (`themes-last-good.json`) so a relaunch with a now-broken or missing file paints it
//! too.
//!
//! The persisted copy is a cache, not truth: it's stored as a theme file (`ResolvedTheme::to_toml`)
//! and read back through the parser, so a key-table change drops whatever no longer passes.

use std::io;
use std::path::{Path, PathBuf};

use cmdr_theme::{
    KeyGroup, KeyOutcome, ParsedTheme, ResolvedTheme, ThemeProblemKind, ThemeSection, ThemeValues, parse_theme,
    theme_key,
};
use serde::{Deserialize, Serialize};

/// The file's name inside the app data dir.
pub const FILE_NAME: &str = "themes-last-good.json";

/// The persisted shape's version; a different one is ignored (and overwritten on the next apply).
const VERSION: u32 = 1;

/// The last good theme for one selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastGood {
    /// The `theme.active` value it belongs to (`file:blue.toml`).
    pub selection: String,
    /// The merged theme that applied.
    pub theme: ResolvedTheme,
}

impl LastGood {
    /// Whether this is the last good theme for `selection`. Exact: a selection spells its file the
    /// way the theme list does, so another spelling is another selection.
    pub fn belongs_to(&self, selection: &str) -> bool {
        self.selection == selection
    }
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    selection: String,
    /// The theme as a plain theme file.
    theme: String,
}

/// Where the last good theme lives for `data_dir`.
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

/// The persisted last good theme, re-validated: every value goes back through the parser, and
/// what fails (a key the table dropped, a grammar that narrowed) is left out. `None` when there's
/// none, or it doesn't read.
pub fn load(data_dir: &Path) -> Option<LastGood> {
    let text = std::fs::read_to_string(path(data_dir)).ok()?;
    let stored: Stored = serde_json::from_str(&text).ok()?;
    if stored.version != VERSION {
        return None;
    }
    let parsed = parse_theme(&stored.theme);
    if !parsed.problems.is_empty() {
        log::debug!(
            target: "themes",
            "The last good theme had {} value(s) that no longer pass; leaving them out",
            parsed.problems.len()
        );
    }
    Some(LastGood {
        selection: stored.selection,
        theme: ResolvedTheme::from(&parsed),
    })
}

/// Persists `last_good`, atomically (a reader never sees half a file).
pub fn save(data_dir: &Path, last_good: &LastGood) -> io::Result<()> {
    let stored = Stored {
        version: VERSION,
        selection: last_good.selection.clone(),
        theme: last_good.theme.to_toml(),
    };
    let json = serde_json::to_vec_pretty(&stored).map_err(io::Error::other)?;
    cmdr_fs::private_file::write_atomically(&path(data_dir), &json)
}

/// Removes the persisted last good theme: the selection moved to one that has none.
pub fn clear(data_dir: &Path) {
    match std::fs::remove_file(path(data_dir)) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => log::warn!(target: "themes", "Couldn't remove the last good theme: {e}"),
    }
}

/// `parsed`, merged, with `last` filling in what this save couldn't say:
///
/// - A top-level color that failed keeps both modes present, as it would have had it parsed.
/// - A key that failed keeps its last good value, in the place it failed: a top-level key in
///   each mode whose own section doesn't set it, a section's key in that mode, a font in the
///   fonts, `appearance` as itself. With no last good value it's left out, so it derives.
/// - A syntax slip (the parser recovered only part of the file) or a failed `extends` keeps every
///   last good value the merge doesn't have, modes included, since the file may have said them in
///   the part that didn't parse.
pub fn merge(parsed: &ParsedTheme, last: Option<&ResolvedTheme>) -> ResolvedTheme {
    let mut merged = ResolvedTheme::from(parsed);
    // A top-level color that failed still says the file colors both modes: had it parsed, the
    // merge would have both. A mode is missing here only when no other top-level color parsed
    // (one would have made it present), so it starts empty.
    let failed_top_color = parsed.statuses.iter().any(|status| {
        status.outcome == KeyOutcome::Failed
            && status.section == ThemeSection::Top
            && theme_key(&status.key).is_some_and(|key| key.kind.is_color())
    });
    if failed_top_color {
        for mode in [&mut merged.light, &mut merged.dark] {
            mode.get_or_insert_with(ThemeValues::new);
        }
    }
    let Some(last) = last else {
        return merged;
    };
    for status in parsed
        .statuses
        .iter()
        .filter(|status| status.outcome == KeyOutcome::Failed)
    {
        let Some(key) = theme_key(&status.key) else {
            continue;
        };
        match key.group {
            KeyGroup::Font => keep(&mut merged.fonts, &last.fonts, key.name),
            KeyGroup::Metadata => {
                if key.name == "appearance" {
                    merged.appearance = last.appearance;
                }
            }
            _ => {
                for (section, merged_mode, last_mode, file_section) in [
                    (ThemeSection::Light, &mut merged.light, &last.light, &parsed.light),
                    (ThemeSection::Dark, &mut merged.dark, &last.dark, &parsed.dark),
                ] {
                    let (Some(merged_mode), Some(last_mode)) = (merged_mode.as_mut(), last_mode) else {
                        continue;
                    };
                    let applies_here = match status.section {
                        // A top-level key gives way where the mode's own section sets it.
                        ThemeSection::Top => !file_section.as_ref().is_some_and(|own| own.contains_key(key.name)),
                        failed_in => failed_in == section,
                    };
                    if applies_here {
                        keep(merged_mode, last_mode, key.name);
                    }
                }
            }
        }
    }

    let partial = parsed
        .problems
        .iter()
        .any(|problem| problem.kind == ThemeProblemKind::SyntaxProblem)
        || parsed
            .statuses
            .iter()
            .any(|status| status.key == "extends" && status.outcome == KeyOutcome::Failed);
    if partial {
        fill_absent(&mut merged.fonts, &last.fonts);
        for (merged_mode, last_mode) in [(&mut merged.light, &last.light), (&mut merged.dark, &last.dark)] {
            match (merged_mode.as_mut(), last_mode) {
                (Some(merged_mode), Some(last_mode)) => fill_absent(merged_mode, last_mode),
                (None, Some(last_mode)) => *merged_mode = Some(last_mode.clone()),
                _ => {}
            }
        }
        if parsed.metadata.appearance.is_none() {
            merged.appearance = last.appearance;
        }
    }
    merged
}

fn keep(values: &mut ThemeValues, last: &ThemeValues, key: &'static str) {
    if let Some(value) = last.get(key) {
        values.insert(key, value.clone());
    }
}

fn fill_absent(values: &mut ThemeValues, last: &ThemeValues) {
    for (key, value) in last {
        values.entry(key).or_insert_with(|| value.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestDir;
    use cmdr_theme::{Appearance, ThemePayload};

    fn resolved(source: &str) -> ResolvedTheme {
        ResolvedTheme::from(&parse_theme(source))
    }

    fn color(values: Option<&ThemeValues>, key: &str) -> Option<String> {
        match values?.get(key)? {
            cmdr_theme::ThemeValue::Color(color) => Some(color.to_hex()),
            other => panic!("{key} isn't a color: {other:?}"),
        }
    }

    #[test]
    fn a_failed_key_keeps_its_last_good_value_and_good_keys_apply_over_it() {
        let last = resolved("text = \"#111111\"\nsurface = \"#222222\"");
        let merged = merge(&parse_theme("text = \"#zzz\"\nsurface = \"#333333\""), Some(&last));
        for mode in [merged.light.as_ref(), merged.dark.as_ref()] {
            assert_eq!(color(mode, "text").as_deref(), Some("#111111ff"));
            assert_eq!(color(mode, "surface").as_deref(), Some("#333333ff"));
        }
    }

    #[test]
    fn a_failed_key_with_no_last_good_value_derives() {
        let last = resolved("surface = \"#222222\"");
        let merged = merge(&parse_theme("text = \"#zzz\""), Some(&last));
        assert_eq!(color(merged.light.as_ref(), "text"), None);
        // A key the file no longer writes at all is gone: the save says so.
        assert_eq!(color(merged.light.as_ref(), "surface"), None);
    }

    #[test]
    fn a_failed_key_keeps_its_value_only_where_it_failed() {
        let last = resolved("text = \"#111111\"\n[dark]\ntext = \"#eeeeee\"");
        // The dark section's key failed: dark keeps its last good, light takes the top level.
        let merged = merge(&parse_theme("text = \"#000000\"\n[dark]\ntext = \"#zzz\""), Some(&last));
        assert_eq!(color(merged.light.as_ref(), "text").as_deref(), Some("#000000ff"));
        assert_eq!(color(merged.dark.as_ref(), "text").as_deref(), Some("#eeeeeeff"));
        // A failed top-level key gives way to a mode section that sets it.
        let merged = merge(&parse_theme("text = \"#zzz\"\n[dark]\ntext = \"#dddddd\""), Some(&last));
        assert_eq!(color(merged.light.as_ref(), "text").as_deref(), Some("#111111ff"));
        assert_eq!(color(merged.dark.as_ref(), "text").as_deref(), Some("#ddddddff"));
    }

    #[test]
    fn a_failed_top_level_color_keeps_both_modes_present_even_with_no_last_good() {
        let merged = merge(&parse_theme("text = \"#zzz\"\n[dark]\ntext = \"#dddddd\""), None);
        assert_eq!(merged.light, Some(ThemeValues::new()));
        assert!(merged.dark.is_some());
    }

    #[test]
    fn fonts_and_appearance_keep_theirs_too() {
        let last = resolved("appearance = \"dark\"\npane-font-size = 14");
        let merged = merge(&parse_theme("appearance = \"blue\"\npane-font-size = 99"), Some(&last));
        assert_eq!(merged.appearance, Appearance::Dark);
        assert_eq!(merged.fonts, last.fonts);
    }

    #[test]
    fn a_syntax_slip_keeps_what_the_unparsed_part_may_have_said() {
        let last = resolved("text = \"#111111\"\nsurface = \"#222222\"\npane-font-size = 14\nappearance = \"dark\"");
        let merged = merge(&parse_theme("surface = \"#333333\"\ntext = \"#11"), Some(&last));
        let light = merged.light.as_ref();
        assert_eq!(color(light, "surface").as_deref(), Some("#333333ff"));
        assert_eq!(color(light, "text").as_deref(), Some("#111111ff"));
        assert_eq!(merged.fonts, last.fonts);
        assert_eq!(merged.appearance, Appearance::Dark);
    }

    #[test]
    fn a_broken_first_read_with_no_last_good_derives_and_a_bad_background_takes_the_house_value() {
        let merged = merge(&parse_theme("background = \"#ff000080\"\ntext = \"#123456\""), None);
        let payload = ThemePayload::from(&merged);
        let light = payload.light.expect("a light payload");
        assert_eq!(light.inputs["background"], "#ffffffff");
        assert_eq!(light.inputs["text"], "#123456ff");
        assert_eq!(light.window_fill, "#ffffffff");
    }

    #[test]
    fn the_persisted_copy_round_trips_and_belongs_to_its_selection_only() {
        let dir = TestDir::new("themes-last-good");
        let last_good = LastGood {
            selection: "file:Blue.toml".into(),
            theme: resolved("accent = \"#4b8fe0\"\n[dark]\nbackground = \"#101010\"\npane-font = \"Menlo, monospace\""),
        };
        save(dir.as_ref(), &last_good).expect("saves");
        let loaded = load(dir.as_ref()).expect("loads");
        assert_eq!(loaded, last_good);
        assert!(loaded.belongs_to("file:Blue.toml"));
        assert!(!loaded.belongs_to("file:blue.toml"));
        assert!(!loaded.belongs_to("file:red.toml"));
        assert!(!loaded.belongs_to("retro-blue"));
        clear(dir.as_ref());
        assert_eq!(load(dir.as_ref()), None);
        clear(dir.as_ref()); // nothing to remove is fine
    }

    #[test]
    fn the_persisted_copy_is_revalidated_and_drops_what_no_longer_passes() {
        let dir = TestDir::new("themes-last-good-stale");
        let stored = serde_json::json!({
            "version": VERSION,
            "selection": "file:blue.toml",
            "theme": "text = \"#111111\"\nretired-key = \"#222222\"\nsurface = \"url(evil)\"\n",
        });
        std::fs::write(path(dir.as_ref()), stored.to_string()).expect("write");
        let loaded = load(dir.as_ref()).expect("loads what passes");
        let light = loaded.theme.light.as_ref();
        assert_eq!(color(light, "text").as_deref(), Some("#111111ff"));
        assert_eq!(color(light, "surface"), None);
        assert_eq!(light.map(ThemeValues::len), Some(1));
    }

    #[test]
    fn another_version_or_garbage_reads_as_none() {
        let dir = TestDir::new("themes-last-good-garbage");
        std::fs::write(path(dir.as_ref()), "{not json").expect("write");
        assert_eq!(load(dir.as_ref()), None);
        let stored = serde_json::json!({ "version": 99, "selection": "file:a.toml", "theme": "" });
        std::fs::write(path(dir.as_ref()), stored.to_string()).expect("write");
        assert_eq!(load(dir.as_ref()), None);
    }
}
