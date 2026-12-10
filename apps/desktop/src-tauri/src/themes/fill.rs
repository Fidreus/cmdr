//! Native window fills: the color a window shows behind its page (during a resize, before the
//! first paint). Each window's fill has one owner at a time: the window's opener sets the
//! CREATION fill (the theme's `background` for an opaque window, read from the frontend's cache),
//! and from the moment the opener reports the window's material, every later apply is Rust's.
//!
//! Only opaque windows get a fill: the main window, viewers, compare windows, and the shortcuts
//! window always are; a glass window (Settings, the queue, Debug) only when it opened opaque
//! (Reduce transparency, or no material on this OS). A fill on a glass window would cover its
//! material. Pure bookkeeping here; `mod.rs` paints the plan.

use std::collections::{BTreeMap, BTreeSet};

/// What the frontend can do, reported by the main window: `color-mix()` support (Safari 16.4's
/// `in oklch`), and whether forced colors are on. Unknown until the first report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSupport {
    /// The webview resolves `color-mix(in oklch, …)`; without it, themes are off.
    pub color_mix: bool,
    /// The OS forces its own colors; the frontend drops the theme while they're on, so fills
    /// follow the house look too.
    pub forced_colors: bool,
}

impl ThemeSupport {
    /// Whether a theme paints at all right now.
    pub const fn paints_themes(self) -> bool {
        self.color_mix && !self.forced_colors
    }
}

/// Whether a window with this label is opaque when its opener never said otherwise.
pub fn opaque_by_label(label: &str) -> bool {
    label == "main" || label == "shortcuts" || label.starts_with("viewer-") || label.starts_with("compare-")
}

/// Which windows are opaque, and the fill each shows as Rust knows it.
#[derive(Debug, Default)]
pub struct Fills {
    /// The material each opener reported: `true` for opaque.
    reported: BTreeMap<String, bool>,
    /// The theme fill (`#rrggbbaa`) each window shows. A window not here shows the house fill
    /// (its platform default or its opener's house color), which nobody needs to repaint.
    themed: BTreeMap<String, String>,
}

impl Fills {
    /// The opener's report: the window `label` opened `opaque` or not, with the theme fill it
    /// painted at creation (`None` for the house fill). A stale one (the theme moved since the
    /// opener read it) is what the window shows, so the next plan repaints it.
    pub fn report(&mut self, label: &str, opaque: bool, creation_fill: Option<&str>) {
        self.reported.insert(label.to_owned(), opaque);
        match creation_fill.filter(|_| opaque) {
            Some(fill) => self.themed.insert(label.to_owned(), fill.to_owned()),
            None => self.themed.remove(label),
        };
    }

    /// What to paint on the open windows `labels` so each opaque one shows `target` (the theme's
    /// fill, `None` for the house look), and records it as done. A window already showing the
    /// target is left alone, and a window that never showed a theme fill needs nothing to go
    /// back to the house look. `house` is the house fill a themed window goes back to. A closed
    /// window (not in `labels`) is forgotten, so a new one reusing its label starts fresh.
    pub fn plan(&mut self, labels: &BTreeSet<String>, target: Option<&str>, house: &str) -> Vec<(String, String)> {
        self.reported.retain(|label, _| labels.contains(label));
        self.themed.retain(|label, _| labels.contains(label));
        let mut plan = Vec::new();
        for label in labels {
            let opaque = self
                .reported
                .get(label)
                .copied()
                .unwrap_or_else(|| opaque_by_label(label));
            if !opaque {
                continue;
            }
            let shown = self.themed.get(label).map(String::as_str);
            match target {
                Some(fill) if shown != Some(fill) => {
                    plan.push((label.clone(), fill.to_owned()));
                    self.themed.insert(label.clone(), fill.to_owned());
                }
                None if shown.is_some() => {
                    plan.push((label.clone(), house.to_owned()));
                    self.themed.remove(label);
                }
                _ => {}
            }
        }
        plan
    }
}

/// `#rrggbbaa` as its four channels.
pub fn channels(hex: &str) -> Option<(u8, u8, u8, u8)> {
    let digits = hex.strip_prefix('#').filter(|digits| digits.len() == 8)?;
    let channel = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    Some((channel(0)?, channel(2)?, channel(4)?, channel(6)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUSE: &str = "#ffffffff";
    const BLUE: &str = "#0000aaff";
    const GRAY: &str = "#f0f0f0ff";

    fn labels(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn opaque_windows_by_label_take_the_theme_and_glass_ones_dont() {
        let mut fills = Fills::default();
        let open = labels(&[
            "main",
            "viewer-1",
            "compare-2",
            "shortcuts",
            "settings",
            "queue",
            "debug",
        ]);
        let plan = fills.plan(&open, Some(BLUE), HOUSE);
        let painted: Vec<_> = plan.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(painted, ["compare-2", "main", "shortcuts", "viewer-1"]);
        assert!(plan.iter().all(|(_, fill)| fill == BLUE));
    }

    #[test]
    fn a_glass_window_that_opened_opaque_takes_fills_and_one_that_didnt_never_does() {
        let mut fills = Fills::default();
        fills.report("settings", true, None);
        fills.report("queue", false, None);
        let plan = fills.plan(&labels(&["settings", "queue"]), Some(BLUE), HOUSE);
        assert_eq!(plan, [("settings".to_owned(), BLUE.to_owned())]);
    }

    #[test]
    fn the_opener_owns_the_creation_fill_and_rust_every_later_apply() {
        let mut fills = Fills::default();
        // The opener painted the theme's fill at creation; the same theme repaints nothing.
        fills.report("viewer-1", true, Some(BLUE));
        assert!(fills.plan(&labels(&["viewer-1"]), Some(BLUE), HOUSE).is_empty());
        // The next theme is Rust's to paint.
        assert_eq!(
            fills.plan(&labels(&["viewer-1"]), Some(GRAY), HOUSE),
            [("viewer-1".to_owned(), GRAY.to_owned())]
        );
    }

    #[test]
    fn a_stale_creation_fill_is_repainted_with_the_current_theme() {
        let mut fills = Fills::default();
        // The opener read an older theme's fill (the theme changed between its read and its
        // report): the window shows GRAY, so the current BLUE still needs painting.
        fills.report("viewer-1", true, Some(GRAY));
        assert_eq!(
            fills.plan(&labels(&["viewer-1"]), Some(BLUE), HOUSE),
            [("viewer-1".to_owned(), BLUE.to_owned())]
        );
        // And one that opened on the house fill while a theme was already current.
        fills.report("viewer-2", true, None);
        assert_eq!(
            fills.plan(&labels(&["viewer-1", "viewer-2"]), Some(BLUE), HOUSE),
            [("viewer-2".to_owned(), BLUE.to_owned())]
        );
    }

    #[test]
    fn back_to_the_house_look_repaints_only_windows_that_showed_a_theme() {
        let mut fills = Fills::default();
        let open = labels(&["main", "viewer-1"]);
        assert!(
            fills.plan(&open, None, HOUSE).is_empty(),
            "the house look never touches a window"
        );
        fills.plan(&labels(&["main"]), Some(BLUE), HOUSE);
        assert_eq!(fills.plan(&open, None, HOUSE), [("main".to_owned(), HOUSE.to_owned())]);
        assert!(fills.plan(&open, None, HOUSE).is_empty());
    }

    #[test]
    fn a_closed_window_is_forgotten() {
        let mut fills = Fills::default();
        fills.report("viewer-1", true, Some(BLUE));
        fills.report("settings", true, Some(BLUE));
        fills.plan(&labels(&[]), Some(BLUE), HOUSE);
        assert!(fills.themed.is_empty() && fills.reported.is_empty());
        // A new window reusing the label starts from the house fill.
        assert_eq!(
            fills.plan(&labels(&["viewer-1"]), Some(BLUE), HOUSE),
            [("viewer-1".to_owned(), BLUE.to_owned())]
        );
    }

    #[test]
    fn channels_read_canonical_hex_only() {
        assert_eq!(channels("#0000aaff"), Some((0, 0, 0xaa, 0xff)));
        assert_eq!(channels("#0000aa"), None);
        assert_eq!(channels("0000aaff"), None);
        assert_eq!(channels("#zz00aaff"), None);
    }
}
