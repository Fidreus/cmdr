//! Core completion: what a theme left out, filled so the frontend and the contrast checker
//! both see one complete set of inputs per mode.
//!
//! Three kinds of fill. The house fill puts the house core value into every plain core input
//! the theme didn't set (and the house hue into each identity hue), so a one-line theme
//! derives everything else from house values. The picks are the few values CSS can't
//! derive on the Safari 15.4 floor (no relative color syntax, so no "black or white, by
//! contrast"): they're computed here on COMPOSITED colors, and each reaches its target
//! ratio by construction. The house anchors (`anchors.rs`) hold each token whose formula
//! misses the house value at that value, while every input the formula reads is the
//! house's. Everything else derives in `app-theme.css`, from the mix constants below,
//! which that sheet mirrors.

use std::collections::BTreeMap;

use crate::anchors::{HOUSE_ANCHORS, HouseAnchor, ModeAnchor};
use crate::color::Rgba;
use crate::contrast::{BLACK, WHITE, black_or_white, contrast, mix, over, step_until};
use crate::keys::{HouseDefault, theme_key};
use crate::parse::{ThemeValue, ThemeValues};

/// AA for text.
pub(crate) const TEXT_TARGET: f64 = 4.5;
/// The non-text target (control outlines).
pub(crate) const NON_TEXT_TARGET: f64 = 3.0;

/// Light or dark: which half of a theme, and of a house value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Light,
    Dark,
}

impl Mode {
    #[cfg(test)]
    pub(crate) const BOTH: [Self; 2] = [Self::Light, Self::Dark];

    /// The value for this mode out of a light / dark pair.
    pub(crate) const fn pick<T: Copy>(self, light: T, dark: T) -> T {
        match self {
            Self::Light => light,
            Self::Dark => dark,
        }
    }
}

/// A share per mode, 0–1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Share {
    pub(crate) light: f64,
    pub(crate) dark: f64,
}

impl Share {
    pub(crate) const fn of(self, mode: Mode) -> f64 {
        mode.pick(self.light, self.dark)
    }
}

/// A status hue's tint: `color-mix(in srgb, <hue> <share>, <background>)`, the backdrop
/// its AA text step targets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StatusTint {
    /// The completion-only input the text step fills (`danger-text`).
    pub(crate) text_input: &'static str,
    /// The public key of the hue (`danger`).
    pub(crate) hue: &'static str,
    /// The hue's share of the tint.
    pub(crate) share: Share,
    /// The token that paints the tint, or `None` when nothing does (success's text sits on
    /// no tint of its own; its share is the info tint's).
    pub(crate) css_token: Option<&'static str>,
}

/// A toast level's fill: `color-mix(in srgb, <hue> <TOAST_TINT>, <surface>)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ToastLevel {
    /// The public key of the level's hue (`text-muted` for the default level).
    pub(crate) hue: &'static str,
    /// The token that paints the fill.
    pub(crate) css_token: &'static str,
}

/// THE mix constants completion shares with `app-theme.css`, which mirrors them: the
/// generated `builtin-themes.resolved.json` carries each mix as completion computes it
/// (`tints`), and the contrast checker holds the sheet's tokens to it. Tune a share here,
/// and the sheet with it.
pub(crate) mod mixes {
    use super::{Share, StatusTint, ToastLevel};

    /// The status tints, one per status hue, and the `-text` input each one's AA step
    /// fills. Danger's are the design's (6% / 18%); warning's are the house tint's alpha
    /// (10% / 15%); info's and success's are read off the house info tint.
    pub(crate) const STATUS_TINTS: [StatusTint; 4] = [
        StatusTint {
            text_input: "danger-text",
            hue: "danger",
            css_token: Some("--color-error-bg"),
            share: Share {
                light: 0.06,
                dark: 0.18,
            },
        },
        StatusTint {
            text_input: "warning-text",
            hue: "warning",
            css_token: Some("--color-warning-bg"),
            share: Share {
                light: 0.10,
                dark: 0.15,
            },
        },
        StatusTint {
            text_input: "info-text",
            hue: "info",
            css_token: Some("--color-info-bg"),
            share: Share {
                light: 0.08,
                dark: 0.12,
            },
        },
        StatusTint {
            text_input: "success-text",
            hue: "success",
            css_token: None,
            share: Share {
                light: 0.08,
                dark: 0.12,
            },
        },
    ];

    /// The git portal's tint, `portal` at 15% (the house `-subtle`), the backdrop
    /// `portal-text` targets.
    pub(crate) const PORTAL_TINT: Share = Share {
        light: 0.15,
        dark: 0.15,
    };
    /// The token that paints the portal tint.
    pub(crate) const PORTAL_TINT_TOKEN: &str = "--color-git-portal-subtle";

    /// `control-border` = `color-mix(in srgb, <text> <share>, <background>)`: text at 56% /
    /// 51% (background 44% / 49%, the design's figures).
    pub(crate) const CONTROL_BORDER_TEXT: Share = Share {
        light: 0.56,
        dark: 0.51,
    };
    /// The token that paints the control border.
    pub(crate) const CONTROL_BORDER_TOKEN: &str = "--color-control-border";

    /// A toast's fill: `color-mix(in srgb, <hue> <share>, <surface>)`.
    pub(crate) const TOAST_TINT: Share = Share {
        light: 0.05,
        dark: 0.05,
    };

    /// The toast levels. The first four share one glyph (`toast-glyph`); the warning level
    /// has its own.
    pub(crate) const TOAST_LEVELS: [ToastLevel; 5] = [
        ToastLevel {
            hue: "text-muted",
            css_token: "--color-toast-default-bg",
        },
        ToastLevel {
            hue: "info",
            css_token: "--color-toast-info-bg",
        },
        ToastLevel {
            hue: "success",
            css_token: "--color-toast-success-bg",
        },
        ToastLevel {
            hue: "danger",
            css_token: "--color-toast-error-bg",
        },
        ToastLevel {
            hue: "warning",
            css_token: "--color-toast-warn-bg",
        },
    ];
}

/// An input completion fills that isn't a public key: the user can't set it, the payload
/// carries it, and `app-theme.css` reads it as `--theme-<name>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DerivedInput {
    /// The input's name (`danger-text`).
    pub(crate) name: &'static str,
    /// The house token it stands in for under a theme.
    pub(crate) css_token: &'static str,
    /// The public inputs the pick reads. An anchor whose formula reads the pick is the
    /// house's while all of these are (`is_house`).
    pub(crate) reads: &'static [&'static str],
}

/// What a status hue's AA step reads.
const STATUS_READS: [&[&str]; 4] = [
    &["danger", "text", "background"],
    &["warning", "text", "background"],
    &["info", "text", "background"],
    &["success", "text", "background"],
];

/// Every completion-only input, beside `THEME_KEYS` (which holds the public ones). The
/// generated key files read it; a test holds it in step with what `complete_mode` writes.
pub(crate) static DERIVED_INPUTS: &[DerivedInput] = &[
    DerivedInput {
        name: "danger-text",
        css_token: "--color-error-text",
        reads: STATUS_READS[0],
    },
    DerivedInput {
        name: "warning-text",
        css_token: "--color-warning-text",
        reads: STATUS_READS[1],
    },
    DerivedInput {
        name: "info-text",
        css_token: "--color-sync-to-left",
        reads: STATUS_READS[2],
    },
    DerivedInput {
        name: "success-text",
        css_token: "--color-shortcut-added",
        reads: STATUS_READS[3],
    },
    DerivedInput {
        name: "portal-text",
        css_token: "--color-git-portal-text",
        reads: &["portal", "text", "background"],
    },
    DerivedInput {
        name: "toast-glyph",
        css_token: "--color-toast-icon-glyph",
        reads: &["text-muted", "info", "success", "danger", "surface", "background"],
    },
    DerivedInput {
        name: "toast-warning-glyph",
        css_token: "--color-toast-warn-icon-glyph",
        reads: &["warning", "surface", "background"],
    },
];

/// The derived input named `name`, if it is one.
fn derived_input(name: &str) -> Option<&'static DerivedInput> {
    DERIVED_INPUTS.iter().find(|input| input.name == name)
}

/// The core inputs the house fill completes: the plain ones, with no "defaults to …" of
/// their own. `accent` (the App color setting decides), `cursor` (the accent at 20%),
/// `cursor-unfocused` (raised surface at 40%), and `cursor-text` (unset) derive or stay
/// unset instead, and so do `pane-background` and `pane-text`, which the sheet follows to
/// the background and text tokens (so increase contrast still lifts the pane text).
pub(crate) const HOUSE_FILLED_CORE: [&str; 11] = [
    "background",
    "surface",
    "text",
    "text-muted",
    "border",
    "selection-text",
    "success",
    "warning",
    "danger",
    "info",
    "highlight",
];

/// The identity hues the sheet reads with no fallback: the house fill puts the house hue
/// into each one the theme left out, as a derived input (so a starter file keeps them
/// commented). A size or age hue is the hue before the sheet's 70% mix (`HouseDefault::Hue`).
pub(crate) const HOUSE_FILLED_HUES: [&str; 13] = [
    "portal",
    "diff-modified",
    "diff-inserted",
    "diff-deleted",
    "size-bytes",
    "size-kb",
    "size-mb",
    "size-gb",
    "size-tb",
    "age-fresh",
    "age-recent",
    "age-aging",
    "age-old",
];

/// One mode, completed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompletedMode {
    /// The theme's own colors plus the house fill: what a starter file writes as active.
    pub(crate) set: BTreeMap<&'static str, Rgba>,
    /// Everything else completion adds: the house hues, the picks, and the house anchors.
    pub(crate) derived: BTreeMap<&'static str, Rgba>,
    /// `accent = "system"`: follow the OS accent whatever the setting says.
    pub(crate) system_accent: bool,
    /// The opaque window fill: `pane-background` over `background`.
    pub(crate) window_fill: Rgba,
    /// Each mix the picks target, by the token that paints it, as completion computes it
    /// (composited over the background): what `app-theme.css` must paint too. The control
    /// border is here only while its formula stands (no key, no bump).
    pub(crate) tints: BTreeMap<&'static str, Rgba>,
}

impl CompletedMode {
    /// Every input, `set` and `derived` together.
    pub(crate) fn inputs(&self) -> impl Iterator<Item = (&'static str, Rgba)> + '_ {
        self.set.iter().chain(&self.derived).map(|(k, v)| (*k, *v))
    }

    /// The input `key`, wherever completion put it.
    fn input(&self, key: &str) -> Option<Rgba> {
        self.set.get(key).or_else(|| self.derived.get(key)).copied()
    }

    /// Whether `key` is still the house's: a public key absent or at its house value, or a
    /// derived input whose every read is. What a house anchor asks of each input its
    /// formula reads.
    pub(crate) fn is_house(&self, key: &str, mode: Mode) -> bool {
        match derived_input(key) {
            Some(input) => input.reads.iter().all(|read| self.is_house(read, mode)),
            None => self
                .input(key)
                .is_none_or(|value| Some(value) == house_color(key, mode)),
        }
    }
}

/// An anchor in `mode`, or `None` where its declaration never applies. A free function,
/// not a method: `anchors` stays a leaf module, with no edge back to `Mode`.
pub(crate) const fn anchor_half(anchor: &HouseAnchor, mode: Mode) -> Option<&ModeAnchor> {
    match mode {
        Mode::Light => anchor.light.as_ref(),
        Mode::Dark => anchor.dark.as_ref(),
    }
}

/// The house value of a `Colors` (or `Hue`) key in a mode.
pub(crate) fn house_color(key: &str, mode: Mode) -> Option<Rgba> {
    match theme_key(key)?.house {
        HouseDefault::Colors { light, dark } | HouseDefault::Hue { light, dark } => Some(mode.pick(light, dark)),
        _ => None,
    }
}

/// Completes one mode's values (already merged: `extends`, top level, section).
pub(crate) fn complete_mode(values: &ThemeValues, mode: Mode) -> CompletedMode {
    let mut out = CompletedMode {
        set: BTreeMap::new(),
        derived: BTreeMap::new(),
        system_accent: false,
        window_fill: WHITE,
        tints: BTreeMap::new(),
    };
    for (key, value) in values {
        match value {
            ThemeValue::Color(color) => {
                out.set.insert(key, *color);
            }
            ThemeValue::SystemAccent => out.system_accent = true,
            ThemeValue::Font(_) | ThemeValue::Integer(_) => {}
        }
    }
    for key in HOUSE_FILLED_CORE {
        if !out.set.contains_key(key)
            && let Some(house) = house_color(key, mode)
        {
            out.set.insert(key, house);
        }
    }

    let given = |key: &str| out.set.get(key).copied();
    let required = |key: &str| given(key).or_else(|| house_color(key, mode)).unwrap_or(BLACK);
    let mut derived = BTreeMap::new();
    let mut tints = BTreeMap::new();
    for key in HOUSE_FILLED_HUES {
        if !out.set.contains_key(key)
            && let Some(house) = house_color(key, mode)
        {
            derived.insert(key, house);
        }
    }

    // `background` parses opaque only; `over` makes that hold for anything, so every
    // backdrop below is opaque.
    let background = over(required("background"), WHITE);
    out.window_fill = over(given("pane-background").unwrap_or(background), background);

    // The cursor: picks only for an opaque bar. A translucent one (the house accent at
    // 20%) keeps each column's own text colors and the house outline.
    if let Some(cursor) = given("cursor").filter(|c| c.is_opaque()) {
        let cursor_text = given("cursor-text").unwrap_or_else(|| {
            let pick = black_or_white(cursor);
            derived.insert("cursor-text", pick);
            pick
        });
        if !out.set.contains_key("selection-cursor-text") {
            let selection = over(required("selection-text"), cursor);
            let pick = step_until(selection, over(cursor_text, cursor), cursor, TEXT_TARGET);
            derived.insert("selection-cursor-text", pick);
        }
        if !out.set.contains_key("cursor-outline") {
            derived.insert("cursor-outline", cursor);
        }
    }

    // The AA text step of each status hue, on its tint.
    let text = required("text");
    for tint in mixes::STATUS_TINTS {
        let hue = over(required(tint.hue), background);
        let backdrop = mix(hue, background, tint.share.of(mode));
        derived.insert(
            tint.text_input,
            step_until(hue, over(text, backdrop), backdrop, TEXT_TARGET),
        );
        if let Some(token) = tint.css_token {
            tints.insert(token, backdrop);
        }
    }
    let portal = over(required("portal"), background);
    let portal_tint = mix(portal, background, mixes::PORTAL_TINT.of(mode));
    derived.insert(
        "portal-text",
        step_until(portal, over(text, portal_tint), portal_tint, TEXT_TARGET),
    );
    tints.insert(mixes::PORTAL_TINT_TOKEN, portal_tint);

    // The control outline: the CSS formula, bumped toward the text only when it falls
    // short of 3:1 on the background.
    if !out.set.contains_key("control-border") {
        let solid_text = over(text, background);
        let formula = mix(solid_text, background, mixes::CONTROL_BORDER_TEXT.of(mode));
        if contrast(formula, background) < NON_TEXT_TARGET {
            derived.insert(
                "control-border",
                step_until(formula, solid_text, background, NON_TEXT_TARGET),
            );
        } else {
            tints.insert(mixes::CONTROL_BORDER_TOKEN, formula);
        }
    }

    // Toast glyphs: black or white on the icon fills. Four levels share one glyph (the
    // default level's hue is `text-muted`), so it's the color with the better worst case;
    // the warning level, last in `TOAST_LEVELS`, has its own.
    let surface = over(required("surface"), background);
    let mut icons = Vec::with_capacity(mixes::TOAST_LEVELS.len());
    for level in mixes::TOAST_LEVELS {
        let hue = required(level.hue);
        let fill = over(mix(hue, surface, mixes::TOAST_TINT.of(mode)), background);
        tints.insert(level.css_token, fill);
        icons.push(over(hue, fill));
    }
    if let Some((warning_icon, shared)) = icons.split_last() {
        let worst = |glyph: Rgba| {
            shared
                .iter()
                .map(|&fill| contrast(glyph, fill))
                .fold(f64::INFINITY, f64::min)
        };
        let glyph = if worst(BLACK) >= worst(WHITE) { BLACK } else { WHITE };
        derived.insert("toast-glyph", glyph);
        derived.insert("toast-warning-glyph", black_or_white(*warning_icon));
    }

    out.derived = derived;
    out.tints = tints;

    // The house anchors: each holds its token at the house value while every input its
    // formula reads is still the house's.
    for anchor in HOUSE_ANCHORS.iter() {
        if let Some(half) = anchor_half(anchor, mode)
            && half.reads.iter().all(|read| out.is_house(read, mode))
        {
            out.derived.insert(&anchor.name, half.value);
        }
    }
    out
}

#[cfg(test)]
#[path = "complete_tests.rs"]
mod tests;
