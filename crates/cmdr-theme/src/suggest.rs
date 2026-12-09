//! "Did you mean `text-muted`?": the nearest real key for a misspelled one, among the keys
//! valid in the section it was written in.

use crate::keys::THEME_KEYS;
use crate::problem::ThemeSection;

/// Furthest a suggestion may be, in single-character edits.
const MAX_DISTANCE: usize = 2;
/// Shortest typed key a prefix match is trusted for.
const MIN_PREFIX_CHARS: usize = 3;

/// The key the user most likely meant, or `None` when nothing is close. Order of
/// preference: the smallest edit distance up to two (earliest in the table on a tie), then
/// the longest real key the typed one starts with (`background-color` → `background`),
/// then the first real key that starts with the typed one (`pane-header` →
/// `pane-header-background`).
pub(crate) fn suggest_key(typed: &str, section: ThemeSection) -> Option<&'static str> {
    let typed = typed.to_lowercase();
    let candidates = || {
        THEME_KEYS
            .iter()
            .filter(move |key| section == ThemeSection::Top || key.allowed_in_mode_sections())
            .map(|key| key.name)
    };

    let nearest = candidates()
        .map(|name| (edit_distance(&typed, name), name))
        .filter(|&(distance, _)| distance <= MAX_DISTANCE)
        .min_by_key(|&(distance, _)| distance);
    if let Some((_, name)) = nearest {
        return Some(name);
    }
    if typed.chars().count() < MIN_PREFIX_CHARS {
        return None;
    }
    candidates()
        .filter(|name| typed.starts_with(name))
        .max_by_key(|name| name.len())
        .or_else(|| candidates().find(|name| name.starts_with(typed.as_str())))
}

/// Levenshtein distance over characters, with an early exit once every cell of a row is
/// past `MAX_DISTANCE` (a long typo can't come back from that).
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > MAX_DISTANCE {
        return MAX_DISTANCE + 1;
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(ca != cb);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        if current.iter().all(|&d| d > MAX_DISTANCE) {
            return MAX_DISTANCE + 1;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typos_within_two_edits_find_their_key() {
        let cases = [
            ("text-mute", "text-muted"),
            ("txt-muted", "text-muted"),
            ("backgroud", "background"),
            ("Background", "background"),
            ("acent", "accent"),
            ("curser", "cursor"),
            ("pane-fnot", "pane-font"),
        ];
        for (typed, want) in cases {
            assert_eq!(suggest_key(typed, ThemeSection::Top), Some(want), "{typed}");
        }
    }

    #[test]
    fn prefixes_suggest_in_both_directions() {
        assert_eq!(suggest_key("background-color", ThemeSection::Top), Some("background"));
        assert_eq!(
            suggest_key("pane-header", ThemeSection::Top),
            Some("pane-header-background")
        );
    }

    #[test]
    fn nothing_close_suggests_nothing() {
        assert_eq!(suggest_key("wallpaper", ThemeSection::Top), None);
        assert_eq!(suggest_key("zz", ThemeSection::Top), None);
    }

    #[test]
    fn a_key_invalid_in_the_section_is_never_suggested() {
        // `fnt` is one edit from `font`, but fonts are top level only.
        assert_eq!(suggest_key("fnt", ThemeSection::Top), Some("font"));
        assert_eq!(suggest_key("fnt", ThemeSection::Dark), None);
        assert_eq!(suggest_key("nme", ThemeSection::Light), None);
        assert_eq!(suggest_key("pane-fnot", ThemeSection::Light), None);
    }

    #[test]
    fn distance_is_levenshtein_with_a_cutoff() {
        assert_eq!(edit_distance("abc", "abc"), 0);
        assert_eq!(edit_distance("abc", "abd"), 1);
        assert_eq!(edit_distance("abc", "ab"), 1);
        assert_eq!(edit_distance("ab", "ba"), 2);
        assert_eq!(edit_distance("abcdef", "a"), MAX_DISTANCE + 1);
        assert_eq!(edit_distance("aaaaaa", "bbbbbb"), MAX_DISTANCE + 1);
    }
}
