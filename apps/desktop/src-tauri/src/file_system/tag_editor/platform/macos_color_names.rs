//! Every name macOS gives the seven system color tags, in every language it ships, so a "Red"
//! tag Finder wrote as "Piros" on a Hungarian Mac reads as the red tag in Cmdr whatever
//! either app's language is now. Finder writes the color's name in the macOS language at the
//! time of tagging and keeps it, so the current language alone isn't enough.
//!
//! The source is Finder's own string table, `FinderKit.framework`'s `LocalizableMerged.loctable`:
//! keys `TG_COLOR_1` … `TG_COLOR_7` per locale, the exact names Finder writes (verified on macOS
//! 27.2.1: 44 locales, `hu` maps 3 → "Bíbor" and 6 → "Piros", `en_GB` 1 → "Grey"; read with
//! `plistlib`, 2026-12-21). `NSWorkspace.fileLabels` was the other candidate and answers the
//! current language only. Read-only, once; a missing or reshaped table (a private framework can
//! move) reads as none, and the English names still match.

use std::sync::LazyLock;

/// Finder's string table holding the tag color names.
const FINDER_STRINGS: &str =
    "/System/Library/PrivateFrameworks/FinderKit.framework/Versions/A/Resources/LocalizableMerged.loctable";

static NAMES: LazyLock<Vec<Vec<String>>> = LazyLock::new(|| read(FINDER_STRINGS));

/// Per color index 1-7 (slot 0 is index 1), every name macOS uses for it, each once.
pub(crate) fn system_color_names() -> Vec<Vec<String>> {
    NAMES.clone()
}

fn read(path: &str) -> Vec<Vec<String>> {
    let Ok(value) = plist::Value::from_file(cmdr_fs::native_text::os_path(path)) else {
        log::info!(target: "tags", "Finder's tag color names aren't where they were; English names only");
        return vec![Vec::new(); 7];
    };
    names_in(&value)
}

/// The names in a loctable value: `{ locale: { "TG_COLOR_<n>": name } }`. Pure, for tests.
fn names_in(table: &plist::Value) -> Vec<Vec<String>> {
    let mut names: Vec<Vec<String>> = vec![Vec::new(); 7];
    let Some(locales) = table.as_dictionary() else {
        return names;
    };
    for (_, strings) in locales {
        let Some(strings) = strings.as_dictionary() else {
            continue;
        };
        for (index, slot) in names.iter_mut().enumerate() {
            let key = format!("TG_COLOR_{}", index + 1);
            if let Some(name) = strings.get(&key).and_then(plist::Value::as_string)
                && !slot.iter().any(|known| known == name)
            {
                slot.push(name.to_string());
            }
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_locales_name_lands_on_its_color_once() {
        let mut hu = plist::Dictionary::new();
        hu.insert("TG_COLOR_6".into(), plist::Value::String("Piros".into()));
        hu.insert("TG_COLOR_0".into(), plist::Value::String("Nincs szín".into()));
        let mut en = plist::Dictionary::new();
        en.insert("TG_COLOR_6".into(), plist::Value::String("Red".into()));
        en.insert("TG_COLOR_1".into(), plist::Value::String("Gray".into()));
        let mut en_au = plist::Dictionary::new();
        en_au.insert("TG_COLOR_6".into(), plist::Value::String("Red".into()));
        let mut table = plist::Dictionary::new();
        table.insert("hu".into(), plist::Value::Dictionary(hu));
        table.insert("en".into(), plist::Value::Dictionary(en));
        table.insert("en_AU".into(), plist::Value::Dictionary(en_au));
        table.insert("LocProvenance".into(), plist::Value::String("x".into()));

        let names = names_in(&plist::Value::Dictionary(table));
        assert_eq!(names.len(), 7);
        assert_eq!(names[0], vec!["Gray".to_string()]);
        let mut red = names[5].clone();
        red.sort();
        assert_eq!(red, vec!["Piros".to_string(), "Red".to_string()]);
    }

    /// The real table, where this Mac has it: Hungarian's red is there.
    #[test]
    fn this_macs_table_knows_piros() {
        let names = read(FINDER_STRINGS);
        if names.iter().all(Vec::is_empty) {
            return; // A macOS without the table: the fallback is the English names.
        }
        assert!(names[5].iter().any(|n| n == "Piros"), "{:?}", names[5]);
        assert!(names[0].iter().any(|n| n == "Grey"), "{:?}", names[0]);
    }
}
