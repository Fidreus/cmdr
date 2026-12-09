//! THE key table: every public theme key, once. The JSON Schema, the starter theme, the
//! website reference, the Go checker's house inputs, and the frontend's `--theme-*` names
//! all derive from `THEME_KEYS`; no other list of keys exists anywhere.
//!
//! House values are the house look's resolved value of the key's CSS token, light then
//! dark, accent at Cmdr gold, as the contrast checker's house snapshot records them
//! (`generated_tests.rs` holds the two equal). Completion-only inputs (the picks that
//! aren't public keys) live beside completion, in `complete::DERIVED_INPUTS`.

use serde::{Deserialize, Serialize};

use crate::color::Rgba;

/// What a key is for, which also decides where it may appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum KeyGroup {
    /// About the theme itself (`name`, `appearance`, `extends`, …). Top level only.
    Metadata,
    /// The 17 colors everything else derives from.
    Core,
    /// Overrides one derived color each.
    Advanced,
    /// The column headers, the selection-info footer, and the function-key bar.
    PaneChrome,
    /// Families, size, and weight. Top level only: a font that changes with dark mode
    /// surprises, and it would double the width caches.
    Font,
}

impl KeyGroup {
    /// Whether keys of this group may appear in `[light]` / `[dark]`.
    pub const fn allowed_in_mode_sections(self) -> bool {
        matches!(self, Self::Core | Self::Advanced | Self::PaneChrome)
    }
}

/// The shape a key's value must have. Also what a `BadValue` problem says was expected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ValueKind {
    /// Free text (`name`, `description`, `author`).
    Text,
    /// `"light"`, `"dark"`, or `"system"`.
    Appearance,
    /// A built-in theme id (`extends`).
    BuiltInId,
    /// A color under the strict grammar.
    Color,
    /// A color, or `"system"` to follow the OS accent (`accent` only).
    AccentColor,
    /// A color with alpha 1 (`background`, the native window fill).
    OpaqueColor,
    /// A font stack.
    FontStack,
    /// A whole number within the key's range.
    Integer,
    /// A table (`[light]`, `[dark]`).
    Table,
}

impl ValueKind {
    /// Whether values of this kind are colors (and so get a `--theme-*` input).
    pub const fn is_color(self) -> bool {
        matches!(self, Self::Color | Self::AccentColor | Self::OpaqueColor)
    }
}

/// What a key looks like when the theme leaves it out and nothing derives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HouseDefault {
    /// No default: metadata, or a key whose absence means "the app decides".
    None,
    /// The CSS token's resolved house value per mode.
    Colors {
        /// In light mode.
        light: Rgba,
        /// In dark mode.
        dark: Rgba,
    },
    /// The accent: the App color setting decides (macOS accent or Cmdr gold). These are
    /// Cmdr gold, the value the house snapshot resolves the accent to.
    AppColor {
        /// Cmdr gold, light mode.
        light: Rgba,
        /// Cmdr gold, dark mode.
        dark: Rgba,
    },
    /// The token is unset in the house look (`cursor-text`: rows keep their own colors).
    Unset,
    /// A palette hue a theme formula mixes into the token (size and age tiers), so the
    /// token's resolved value isn't the hue itself in every mode. Light is the house
    /// light value; dark is the house dark hue before its mix.
    Hue {
        /// In light mode.
        light: Rgba,
        /// In dark mode.
        dark: Rgba,
    },
    /// A font stack the house look sets in CSS, per platform look.
    PlatformFont,
    /// A number (font size in px at 100% text size, or font weight).
    Number(u16),
}

/// One public theme key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeKey {
    /// The TOML key, kebab-case (`text-muted`).
    pub name: &'static str,
    /// What it's for, and where it may appear.
    pub group: KeyGroup,
    /// The shape its value must have.
    pub kind: ValueKind,
    /// The CSS custom property it feeds (`--color-text-secondary`). `None` for metadata.
    pub css_token: Option<&'static str>,
    /// The house look's value.
    pub house: HouseDefault,
    /// Inclusive bounds, for `Integer` keys only.
    pub range: Option<(u16, u16)>,
    /// One line for the schema, the starter file, and the reference page. User-facing.
    pub doc: &'static str,
}

impl ThemeKey {
    /// The `--theme-<key>` input the frontend writes, for color keys. Fonts write their
    /// CSS token directly and metadata writes nothing, so those return `None`.
    pub fn theme_input(&self) -> Option<String> {
        self.kind.is_color().then(|| format!("--theme-{}", self.name))
    }

    /// Whether the key may appear in `[light]` / `[dark]`.
    pub const fn allowed_in_mode_sections(&self) -> bool {
        self.group.allowed_in_mode_sections()
    }
}

/// The key prefix reserved for per-type row colors (`file-type-<category>` and
/// `file-type-<category>-selected`). Parsed and checked, never applied, until those land.
pub(crate) const RESERVED_FILE_TYPE_PREFIX: &str = "file-type-";

const CMDR_GOLD_LIGHT: Rgba = Rgba::from_rgb_hex(0xd4a006);
const CMDR_GOLD_DARK: Rgba = Rgba::from_rgb_hex(0xffc206);

const fn colors(light: u32, dark: u32) -> HouseDefault {
    HouseDefault::Colors {
        light: Rgba::from_rgb_hex(light),
        dark: Rgba::from_rgb_hex(dark),
    }
}

const fn colors_alpha(light: u32, dark: u32) -> HouseDefault {
    HouseDefault::Colors {
        light: Rgba::from_rgba_hex(light),
        dark: Rgba::from_rgba_hex(dark),
    }
}

const fn hue(light: u32, dark: u32) -> HouseDefault {
    HouseDefault::Hue {
        light: Rgba::from_rgb_hex(light),
        dark: Rgba::from_rgb_hex(dark),
    }
}

const fn meta(name: &'static str, kind: ValueKind, doc: &'static str) -> ThemeKey {
    ThemeKey {
        name,
        group: KeyGroup::Metadata,
        kind,
        css_token: None,
        house: HouseDefault::None,
        range: None,
        doc,
    }
}

const fn color(
    name: &'static str,
    group: KeyGroup,
    css_token: &'static str,
    house: HouseDefault,
    doc: &'static str,
) -> ThemeKey {
    ThemeKey {
        name,
        group,
        kind: ValueKind::Color,
        css_token: Some(css_token),
        house,
        range: None,
        doc,
    }
}

const fn core(name: &'static str, css_token: &'static str, house: HouseDefault, doc: &'static str) -> ThemeKey {
    color(name, KeyGroup::Core, css_token, house, doc)
}

const fn advanced(name: &'static str, css_token: &'static str, house: HouseDefault, doc: &'static str) -> ThemeKey {
    color(name, KeyGroup::Advanced, css_token, house, doc)
}

const fn chrome(name: &'static str, css_token: &'static str, house: HouseDefault, doc: &'static str) -> ThemeKey {
    color(name, KeyGroup::PaneChrome, css_token, house, doc)
}

const fn font(
    name: &'static str,
    kind: ValueKind,
    css_token: &'static str,
    house: HouseDefault,
    range: Option<(u16, u16)>,
    doc: &'static str,
) -> ThemeKey {
    ThemeKey {
        name,
        group: KeyGroup::Font,
        kind,
        css_token: Some(css_token),
        house,
        range,
        doc,
    }
}

/// Every public theme key, in the order the schema and the starter list them.
pub static THEME_KEYS: &[ThemeKey] = &[
    // Metadata
    meta("name", ValueKind::Text, "The theme's name, as the theme list shows it."),
    meta("description", ValueKind::Text, "A sentence about the theme."),
    meta("author", ValueKind::Text, "Who made the theme."),
    meta(
        "appearance",
        ValueKind::Appearance,
        "\"light\" or \"dark\" sets the app's appearance while the theme is on; \"system\" (the default) follows the system setting. A theme with a dark background should set \"dark\", so menus and native controls match it.",
    ),
    meta(
        "extends",
        ValueKind::BuiltInId,
        "A built-in theme to start from (\"retro-blue\" or \"classic-gray\"). Your keys go on top.",
    ),
    // Core colors
    ThemeKey {
        name: "background",
        group: KeyGroup::Core,
        kind: ValueKind::OpaqueColor,
        css_token: Some("--color-bg-primary"),
        house: colors(0xffffff, 0x1e1e1e),
        range: None,
        doc: "The window canvas: content areas, the viewer, and the compare window. Needs a solid color, since it also fills the window.",
    },
    core(
        "surface",
        "--color-bg-secondary",
        colors(0xf5f5f5, 0x2a2a2a),
        "The frame around the content: the title bar, tab bar, column headers, footers, and cards.",
    ),
    core("text", "--color-text-primary", colors(0x262626, 0xdddddd), "Main text."),
    core(
        "text-muted",
        "--color-text-secondary",
        colors(0x666666, 0xc4c4c4),
        "Quieter text: labels, sizes, and dates.",
    ),
    core(
        "border",
        "--color-border",
        colors(0xdddddd, 0x444444),
        "Lines between areas.",
    ),
    ThemeKey {
        name: "accent",
        group: KeyGroup::Core,
        kind: ValueKind::AccentColor,
        css_token: Some("--color-accent"),
        house: HouseDefault::AppColor {
            light: CMDR_GOLD_LIGHT,
            dark: CMDR_GOLD_DARK,
        },
        range: None,
        doc: "The app color: buttons, focus, and the cursor. \"system\" follows the system accent color. Leave it out to keep the App color setting.",
    },
    core(
        "pane-background",
        "--color-pane-base-bg",
        colors(0xffffff, 0x1e1e1e),
        "The file list's canvas. Defaults to background.",
    ),
    core(
        "pane-text",
        "--color-pane-fg",
        colors(0x262626, 0xdddddd),
        "Item names in the file list. Defaults to text.",
    ),
    core(
        "cursor",
        "--color-cursor-active",
        colors_alpha(0xd4a00633, 0xffc20633),
        "The cursor bar in the focused pane. Defaults to the accent at 20%. An opaque color makes a solid bar.",
    ),
    ThemeKey {
        name: "cursor-text",
        group: KeyGroup::Core,
        kind: ValueKind::Color,
        css_token: Some("--color-cursor-fg"),
        house: HouseDefault::Unset,
        range: None,
        doc: "Text on the cursor row. Leave it out to keep each column's own color.",
    },
    core(
        "cursor-unfocused",
        "--color-cursor-inactive",
        colors_alpha(0xe8e8e866, 0x33333366),
        "The cursor bar in the other pane. \"transparent\" is fine: a thin outline still marks the spot.",
    ),
    core(
        "selection-text",
        "--color-selection-fg-primary",
        colors(0xcc0000, 0xffa0a0),
        "Names of selected items.",
    ),
    core(
        "success",
        "--color-allow",
        colors(0x2e7d32, 0x66bb6a),
        "Good news: done, allowed, added.",
    ),
    core(
        "warning",
        "--color-warning",
        colors(0xe65100, 0xf5a623),
        "Heads-up messages.",
    ),
    core(
        "danger",
        "--color-error",
        colors(0xd32f2f, 0xf44336),
        "Problems and destructive actions.",
    ),
    core(
        "info",
        "--color-info",
        colors(0x3d77e4, 0x5782f0),
        "Neutral notes and tips.",
    ),
    core(
        "highlight",
        "--color-highlight",
        colors_alpha(0xffd50066, 0xffd564e6),
        "Search matches.",
    ),
    // Advanced colors
    advanced(
        "surface-raised",
        "--color-bg-tertiary",
        colors(0xe8e8e8, 0x333333),
        "Raised surfaces like hovered buttons. Derived from surface and text.",
    ),
    advanced(
        "dialog-background",
        "--color-bg-dialog",
        colors(0xebebeb, 0x232323),
        "Dialog backgrounds. Derived from surface.",
    ),
    advanced(
        "tab-inactive",
        "--color-bg-tab-inactive",
        colors(0xe6e6e6, 0x1e1e1e),
        "Tabs that aren't selected. Derived from surface.",
    ),
    advanced(
        "text-faint",
        "--color-text-tertiary",
        colors(0x666666, 0xaaaaaa),
        "The quietest text: hints and placeholders. Derived from text-muted.",
    ),
    advanced(
        "border-strong",
        "--color-border-strong",
        colors(0xbbbbbb, 0x555555),
        "Lines that need to stand out. Derived from border and text.",
    ),
    advanced(
        "border-subtle",
        "--color-border-subtle",
        colors(0xe8e8e8, 0x333333),
        "Faint dividers. Derived from border and background.",
    ),
    advanced(
        "control-border",
        "--color-control-border",
        colors(0x858585, 0x808080),
        "Outlines of fields, checkboxes, and buttons. Kept at 3:1 against the background.",
    ),
    advanced(
        "selection-cursor-text",
        "--color-selection-fg-cursor",
        colors(0xa30000, 0xffb3b3),
        "A selected item's name under the cursor. Derived from selection-text.",
    ),
    advanced(
        "cursor-outline",
        "--color-cursor-outline",
        colors_alpha(0xd4a00659, 0xffc20659),
        "The thin line around the cursor bar. Derived from cursor.",
    ),
    advanced(
        "highlight-current",
        "--color-highlight-active",
        colors_alpha(0xff963299, 0xff9664e6),
        "The search match you're on. Derived from highlight and warning.",
    ),
    advanced(
        "portal",
        "--color-git-portal",
        colors(0x0d7c8a, 0x4dd0e1),
        "Git history views.",
    ),
    advanced(
        "diff-modified",
        "--color-diff-modified-border",
        colors(0x7892c1, 0x5b80b2),
        "Changed lines when comparing files.",
    ),
    advanced(
        "diff-inserted",
        "--color-diff-inserted-border",
        colors(0x639f63, 0x5a8f61),
        "Added lines when comparing files.",
    ),
    advanced(
        "diff-deleted",
        "--color-diff-deleted-border",
        colors(0x919191, 0x7a7a7a),
        "Removed lines when comparing files.",
    ),
    advanced(
        "size-bytes",
        "--color-size-bytes",
        hue(0x097309, 0x44bb44),
        "Sizes under 1 KB, with the Rainbow size colors.",
    ),
    advanced(
        "size-kb",
        "--color-size-kb",
        hue(0x806300, 0xf0c000),
        "Sizes in KB, with the Rainbow size colors.",
    ),
    advanced(
        "size-mb",
        "--color-size-mb",
        hue(0x9a4800, 0xff8c00),
        "Sizes in MB, with the Rainbow size colors.",
    ),
    advanced(
        "size-gb",
        "--color-size-gb",
        hue(0xc01e1e, 0xff4444),
        "Sizes in GB, with the Rainbow size colors.",
    ),
    advanced(
        "size-tb",
        "--color-size-tb",
        hue(0x7a30b0, 0xc060ff),
        "Sizes in TB, with the Rainbow size colors.",
    ),
    advanced(
        "age-fresh",
        "--color-age-fresh",
        hue(0x097309, 0x5fd16a),
        "The newest dates, with the Wilting date colors.",
    ),
    advanced(
        "age-recent",
        "--color-age-recent",
        hue(0x7e7800, 0xa8d040),
        "Recent dates, with the Wilting date colors.",
    ),
    advanced(
        "age-aging",
        "--color-age-aging",
        hue(0x8a5a00, 0xdcc24a),
        "Older dates, with the Wilting date colors.",
    ),
    advanced(
        "age-old",
        "--color-age-old",
        hue(0x6e2a08, 0xd49858),
        "The oldest dates, with the Wilting date colors.",
    ),
    // Pane chrome
    chrome(
        "pane-header-background",
        "--color-pane-header-bg",
        colors(0xf5f5f5, 0x2a2a2a),
        "Column headers. Defaults to surface.",
    ),
    chrome(
        "pane-header-text",
        "--color-pane-header-fg",
        colors(0x666666, 0xc4c4c4),
        "Column header labels. Defaults to text-muted.",
    ),
    chrome(
        "pane-footer-background",
        "--color-pane-footer-bg",
        colors(0xf5f5f5, 0x2a2a2a),
        "The selection summary under each pane. Defaults to surface.",
    ),
    chrome(
        "pane-footer-text",
        "--color-pane-footer-fg",
        colors(0x666666, 0xc4c4c4),
        "Text in the selection summary. Defaults to text-muted.",
    ),
    chrome(
        "function-keys-background",
        "--color-function-keys-bg",
        colors(0xf5f5f5, 0x2a2a2a),
        "The function-key bar. Defaults to surface.",
    ),
    chrome(
        "function-keys-text",
        "--color-function-keys-fg",
        colors(0x262626, 0xdddddd),
        "Labels on the function-key bar. Defaults to text.",
    ),
    // Fonts
    font(
        "font",
        ValueKind::FontStack,
        "--font-system",
        HouseDefault::PlatformFont,
        None,
        "The app's font, as a list like \"'Inter', sans-serif\". Dialogs, Settings, and menus use it.",
    ),
    font(
        "pane-font",
        ValueKind::FontStack,
        "--font-pane",
        HouseDefault::PlatformFont,
        None,
        "The file list's font. Defaults to font.",
    ),
    font(
        "pane-font-size",
        ValueKind::Integer,
        "--font-size-pane",
        HouseDefault::Number(13),
        Some((9, 24)),
        "The file list's text size in pixels at 100% text size, 9 to 24. The Text size setting still scales it.",
    ),
    font(
        "pane-font-weight",
        ValueKind::Integer,
        "--font-weight-pane",
        HouseDefault::Number(400),
        Some((100, 900)),
        "The file list's font weight, 100 to 900. 400 is regular, 700 is bold.",
    ),
    font(
        "mono-font",
        ValueKind::FontStack,
        "--font-mono",
        HouseDefault::PlatformFont,
        None,
        "The monospace font for the viewer, code, and paths.",
    ),
];

/// Looks a key up by its TOML name.
pub fn theme_key(name: &str) -> Option<&'static ThemeKey> {
    THEME_KEYS.iter().find(|key| key.name == name)
}

/// Whether a key name falls under the prefix reserved for per-type row colors, in one of
/// its two shapes: `file-type-<category>` or `file-type-<category>-selected`, where a
/// category is lowercase letters, digits, and inner hyphens.
pub(crate) fn is_reserved_file_type_key(name: &str) -> bool {
    let Some(category) = name.strip_prefix(RESERVED_FILE_TYPE_PREFIX) else {
        return false;
    };
    let category = category.strip_suffix("-selected").unwrap_or(category);
    !category.is_empty()
        && !category.starts_with('-')
        && !category.ends_with('-')
        && category
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn names_are_unique_kebab_case_and_tokens_unique() {
        let mut names = HashSet::new();
        let mut tokens = HashSet::new();
        for key in THEME_KEYS {
            assert!(names.insert(key.name), "duplicate key {}", key.name);
            assert!(
                key.name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "{} isn't kebab-case",
                key.name
            );
            if let Some(token) = key.css_token {
                assert!(tokens.insert(token), "two keys feed {token}");
                assert!(token.starts_with("--color-") || token.starts_with("--font-"), "{token}");
            }
            assert!(!key.name.starts_with(RESERVED_FILE_TYPE_PREFIX));
            assert!(!key.doc.is_empty() && key.doc.ends_with('.'), "{}'s doc", key.name);
        }
    }

    #[test]
    fn the_group_counts_match_the_design() {
        let count = |group| THEME_KEYS.iter().filter(|k| k.group == group).count();
        assert_eq!(count(KeyGroup::Metadata), 5);
        assert_eq!(count(KeyGroup::Core), 17);
        assert_eq!(count(KeyGroup::Advanced), 23);
        assert_eq!(count(KeyGroup::PaneChrome), 6);
        assert_eq!(count(KeyGroup::Font), 5);
    }

    #[test]
    fn every_key_carries_what_its_group_and_kind_need() {
        for key in THEME_KEYS {
            match key.group {
                KeyGroup::Metadata => {
                    assert_eq!(key.css_token, None, "{}", key.name);
                    assert_eq!(key.house, HouseDefault::None, "{}", key.name);
                }
                KeyGroup::Core | KeyGroup::Advanced | KeyGroup::PaneChrome => {
                    assert!(key.kind.is_color(), "{}", key.name);
                    assert!(key.css_token.is_some_and(|t| t.starts_with("--color-")), "{}", key.name);
                    assert_ne!(key.house, HouseDefault::None, "{}", key.name);
                }
                KeyGroup::Font => {
                    assert!(
                        matches!(key.kind, ValueKind::FontStack | ValueKind::Integer),
                        "{}",
                        key.name
                    );
                    assert!(key.css_token.is_some_and(|t| t.starts_with("--font-")), "{}", key.name);
                }
            }
            assert_eq!(key.range.is_some(), key.kind == ValueKind::Integer, "{}", key.name);
            assert_eq!(key.theme_input().is_some(), key.kind.is_color(), "{}", key.name);
        }
        assert_eq!(
            theme_key("background").and_then(ThemeKey::theme_input).as_deref(),
            Some("--theme-background")
        );
    }

    #[test]
    fn only_background_must_be_opaque_and_only_accent_takes_system() {
        let of_kind = |kind| {
            THEME_KEYS
                .iter()
                .filter(|k| k.kind == kind)
                .map(|k| k.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(of_kind(ValueKind::OpaqueColor), ["background"]);
        assert_eq!(of_kind(ValueKind::AccentColor), ["accent"]);
    }

    #[test]
    fn reserved_file_type_keys_have_exactly_two_shapes() {
        for ok in [
            "file-type-image",
            "file-type-image-selected",
            "file-type-source-code",
            "file-type-mp3",
        ] {
            assert!(is_reserved_file_type_key(ok), "{ok}");
        }
        for not in [
            "file-type-",
            "file-type--x",
            "file-type-x-",
            "file-type-Image",
            "file-types",
            "text",
        ] {
            assert!(!is_reserved_file_type_key(not), "{not}");
        }
    }
}
