//! Core completion: what a theme left out, filled so the frontend and the contrast checker
//! both see one complete set of inputs per mode.
//!
//! Two kinds of fill. The house fill puts the house core value into every plain core input
//! the theme didn't set, so a one-line theme derives everything else from house values.
//! The picks are the few values CSS can't derive on the Safari 15.4 floor (no relative
//! color syntax, so no "black or white, by contrast"): they're computed here on
//! COMPOSITED colors, and each reaches its target ratio by construction. Everything else
//! derives in `app-theme.css`, from the mix constants below, which that sheet mirrors.

use std::collections::BTreeMap;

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
}

/// THE mix constants completion shares with `app-theme.css`, which mirrors them (and a
/// cross-test holds the two equal). Tune a share here, and the sheet with it.
pub(crate) mod mixes {
    use super::{Share, StatusTint};

    /// The status tints, one per status hue, and the `-text` input each one's AA step
    /// fills. Danger's are the design's (6% / 18%); warning's are the house tint's alpha
    /// (10% / 15%); info's and success's are read off the house info tint.
    pub(crate) const STATUS_TINTS: [StatusTint; 4] = [
        StatusTint {
            text_input: "danger-text",
            hue: "danger",
            share: Share {
                light: 0.06,
                dark: 0.18,
            },
        },
        StatusTint {
            text_input: "warning-text",
            hue: "warning",
            share: Share {
                light: 0.10,
                dark: 0.15,
            },
        },
        StatusTint {
            text_input: "info-text",
            hue: "info",
            share: Share {
                light: 0.08,
                dark: 0.12,
            },
        },
        StatusTint {
            text_input: "success-text",
            hue: "success",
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

    /// `control-border` = `color-mix(in srgb, <text> <share>, <background>)`: text at 56% /
    /// 51% (background 44% / 49%, the design's figures).
    pub(crate) const CONTROL_BORDER_TEXT: Share = Share {
        light: 0.56,
        dark: 0.51,
    };

    /// A toast's fill: `color-mix(in srgb, <hue> <share>, <surface>)`.
    pub(crate) const TOAST_TINT: Share = Share {
        light: 0.05,
        dark: 0.05,
    };
}

/// An input completion fills that isn't a public key: the user can't set it, the payload
/// carries it, and `app-theme.css` reads it as `--theme-<name>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DerivedInput {
    /// The input's name (`danger-text`).
    pub(crate) name: &'static str,
    /// The house token it stands in for under a theme.
    pub(crate) css_token: &'static str,
    /// The house token's hand-tuned value, light then dark (the house snapshot's, which a
    /// test holds it to). The pick returns it while every input it reads is the house's.
    pub(crate) house: [Rgba; 2],
    /// The inputs the pick reads: change any one and the pick computes instead.
    pub(crate) reads: &'static [&'static str],
}

impl DerivedInput {
    pub(crate) const fn house(&self, mode: Mode) -> Rgba {
        mode.pick(self.house[0], self.house[1])
    }
}

const fn house_pair(light: u32, dark: u32) -> [Rgba; 2] {
    [Rgba::from_rgb_hex(light), Rgba::from_rgb_hex(dark)]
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
        house: house_pair(0xb91c1c, 0xfca5a5),
        reads: STATUS_READS[0],
    },
    DerivedInput {
        name: "warning-text",
        css_token: "--color-warning-text",
        house: house_pair(0x9a3412, 0xfdba74),
        reads: STATUS_READS[1],
    },
    DerivedInput {
        name: "info-text",
        css_token: "--color-sync-to-left",
        house: house_pair(0x1d4ed8, 0x7cb4fa),
        reads: STATUS_READS[2],
    },
    DerivedInput {
        name: "success-text",
        css_token: "--color-shortcut-added",
        house: house_pair(0x1b5e20, 0x66bb6a),
        reads: STATUS_READS[3],
    },
    DerivedInput {
        name: "portal-text",
        css_token: "--color-git-portal-text",
        house: house_pair(0x0a5d68, 0x80deea),
        reads: &["portal", "text", "background"],
    },
    DerivedInput {
        name: "toast-glyph",
        css_token: "--color-toast-icon-glyph",
        house: house_pair(0xffffff, 0xffffff),
        reads: &["text-muted", "info", "success", "danger", "surface", "background"],
    },
    DerivedInput {
        name: "toast-warning-glyph",
        css_token: "--color-toast-warn-icon-glyph",
        house: house_pair(0x2b2412, 0x2b2412),
        reads: &["warning", "surface", "background"],
    },
];

/// The derived input named `name`.
fn derived_input(name: &str) -> &'static DerivedInput {
    DERIVED_INPUTS
        .iter()
        .find(|input| input.name == name)
        .expect("every pick is a derived input")
}

/// The core inputs the house fill completes: the plain ones, with no "defaults to …" of
/// their own. `accent` (the App color setting decides), `cursor` (the accent at 20%),
/// `cursor-unfocused` (raised surface at 40%), and `cursor-text` (unset) derive or stay
/// unset instead; `pane-background` and `pane-text` copy `background` and `text`.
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

/// One mode, completed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompletedMode {
    /// The theme's own colors plus the house fill: what a starter file writes as active.
    pub(crate) set: BTreeMap<&'static str, Rgba>,
    /// Everything else completion adds: the pane aliases and the picks.
    pub(crate) derived: BTreeMap<&'static str, Rgba>,
    /// `accent = "system"`: follow the OS accent whatever the setting says.
    pub(crate) system_accent: bool,
    /// The opaque window fill: `pane-background` over `background`.
    pub(crate) window_fill: Rgba,
}

impl CompletedMode {
    /// Every input, `set` and `derived` together.
    pub(crate) fn inputs(&self) -> impl Iterator<Item = (&'static str, Rgba)> + '_ {
        self.set.iter().chain(&self.derived).map(|(k, v)| (*k, *v))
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

    // `background` parses opaque only; `over` makes that hold for anything, so every
    // backdrop below is opaque.
    let background = over(required("background"), WHITE);
    let pane_background = given("pane-background").unwrap_or(background);
    let pane_text = given("pane-text").unwrap_or_else(|| required("text"));
    if !out.set.contains_key("pane-background") {
        derived.insert("pane-background", pane_background);
    }
    if !out.set.contains_key("pane-text") {
        derived.insert("pane-text", pane_text);
    }
    let pane = over(pane_background, background);
    out.window_fill = pane;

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

    // A pick whose every input is the house's is the house's own hand-tuned value, so the
    // house inputs reproduce the house look exactly; any changed input computes it.
    let is_house = |key: &str| given(key).is_none_or(|value| Some(value) == house_color(key, mode));
    let house_or = |name: &'static str, compute: &dyn Fn() -> Rgba| {
        let input = derived_input(name);
        if input.reads.iter().all(|key| is_house(key)) {
            input.house(mode)
        } else {
            compute()
        }
    };

    // The AA text step of each status hue, on its tint.
    let text = required("text");
    for tint in mixes::STATUS_TINTS {
        let pick = house_or(tint.text_input, &|| {
            let hue = over(required(tint.hue), background);
            let backdrop = mix(hue, background, tint.share.of(mode));
            step_until(hue, over(text, backdrop), backdrop, TEXT_TARGET)
        });
        derived.insert(tint.text_input, pick);
    }
    let portal_text = house_or("portal-text", &|| {
        let portal = over(required("portal"), background);
        let portal_tint = mix(portal, background, mixes::PORTAL_TINT.of(mode));
        step_until(portal, over(text, portal_tint), portal_tint, TEXT_TARGET)
    });
    derived.insert("portal-text", portal_text);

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
        }
    }

    // Toast glyphs: black or white on the icon fills. Four levels share one glyph (the
    // default level's hue is `text-muted`), so it's the color with the better worst case;
    // the warning level has its own.
    let surface = over(required("surface"), background);
    let icon = |hue: &str| {
        let hue = required(hue);
        let fill = over(mix(hue, surface, mixes::TOAST_TINT.of(mode)), background);
        over(hue, fill)
    };
    let glyph = house_or("toast-glyph", &|| {
        let shared = ["text-muted", "info", "success", "danger"].map(icon);
        let worst = |glyph: Rgba| {
            shared
                .iter()
                .map(|&fill| contrast(glyph, fill))
                .fold(f64::INFINITY, f64::min)
        };
        if worst(BLACK) >= worst(WHITE) { BLACK } else { WHITE }
    });
    derived.insert("toast-glyph", glyph);
    let warning_glyph = house_or("toast-warning-glyph", &|| black_or_white(icon("warning")));
    derived.insert("toast-warning-glyph", warning_glyph);

    out.derived = derived;
    out
}

#[cfg(test)]
#[path = "complete_tests.rs"]
mod tests;
