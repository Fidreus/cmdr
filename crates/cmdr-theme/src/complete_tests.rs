//! Completion, rule by rule, plus the property that every pick reaches its target ratio on
//! any core palette (design § Contrast and parity guards, 3).

use proptest::prelude::*;

use super::*;
use crate::contrast::contrast;

fn hex(value: u32) -> Rgba {
    Rgba::from_rgb_hex(value)
}

fn values(pairs: &[(&'static str, Rgba)]) -> ThemeValues {
    pairs.iter().map(|(k, v)| (*k, ThemeValue::Color(*v))).collect()
}

#[test]
fn an_empty_theme_fills_every_plain_core_input_with_the_house_value() {
    for mode in Mode::BOTH {
        let done = complete_mode(&ThemeValues::new(), mode);
        let keys: Vec<_> = done.set.keys().copied().collect();
        let mut want = HOUSE_FILLED_CORE.to_vec();
        want.sort_unstable();
        assert_eq!(keys, want);
        for key in HOUSE_FILLED_CORE {
            assert_eq!(done.set.get(key).copied(), house_color(key, mode), "{key}");
        }
        // The pane aliases copy background and text; the cursor stays the CSS's.
        assert_eq!(done.derived.get("pane-background"), done.set.get("background"));
        assert_eq!(done.derived.get("pane-text"), done.set.get("text"));
        for absent in [
            "cursor",
            "cursor-text",
            "selection-cursor-text",
            "cursor-outline",
            "accent",
        ] {
            assert!(
                !done.derived.contains_key(absent) && !done.set.contains_key(absent),
                "{absent}"
            );
        }
        assert!(!done.system_accent);
    }
}

#[test]
fn the_house_control_border_formula_passes_so_nothing_is_bumped() {
    for mode in Mode::BOTH {
        assert!(
            !complete_mode(&ThemeValues::new(), mode)
                .derived
                .contains_key("control-border")
        );
    }
}

#[test]
fn a_low_contrast_palette_bumps_the_control_border_toward_the_text() {
    let theme = values(&[("background", hex(0x808080)), ("text", hex(0x9a9a9a))]);
    let done = complete_mode(&theme, Mode::Light);
    let bumped = done.derived["control-border"];
    assert!(contrast(bumped, hex(0x808080)) >= NON_TEXT_TARGET);
}

#[test]
fn the_themes_own_values_win_and_a_concrete_accent_is_an_input() {
    let theme = values(&[
        ("text", hex(0x111111)),
        ("accent", hex(0x4b8fe0)),
        ("control-border", hex(0x999999)),
    ]);
    let done = complete_mode(&theme, Mode::Dark);
    assert_eq!(done.set["text"], hex(0x111111));
    assert_eq!(done.set["accent"], hex(0x4b8fe0));
    assert_eq!(done.set["control-border"], hex(0x999999));
    assert!(!done.derived.contains_key("control-border"));
}

#[test]
fn a_system_accent_is_a_flag_not_an_input() {
    let mut theme = ThemeValues::new();
    theme.insert("accent", ThemeValue::SystemAccent);
    let done = complete_mode(&theme, Mode::Light);
    assert!(done.system_accent);
    assert!(!done.set.contains_key("accent"));
}

#[test]
fn an_opaque_cursor_gets_its_text_selection_text_and_outline_picked() {
    let navy = hex(0x000080);
    let done = complete_mode(&values(&[("cursor", navy)]), Mode::Light);
    assert_eq!(done.derived["cursor-text"], WHITE);
    assert_eq!(done.derived["cursor-outline"], navy);
    let selection = done.derived["selection-cursor-text"];
    assert!(contrast(selection, navy) >= TEXT_TARGET);
    // The nearest step from the house red toward white, not white itself.
    assert_ne!(selection, WHITE);
}

#[test]
fn a_set_cursor_text_is_kept_and_steers_the_selection_pick() {
    let cyan = hex(0x00aaaa);
    let done = complete_mode(&values(&[("cursor", cyan), ("cursor-text", BLACK)]), Mode::Dark);
    assert!(!done.derived.contains_key("cursor-text"));
    assert!(contrast(done.derived["selection-cursor-text"], cyan) >= TEXT_TARGET);
}

#[test]
fn a_translucent_cursor_picks_nothing() {
    let done = complete_mode(&values(&[("cursor", Rgba::from_rgba_hex(0x0000ff80))]), Mode::Light);
    for key in ["cursor-text", "selection-cursor-text", "cursor-outline"] {
        assert!(!done.derived.contains_key(key), "{key}");
    }
}

#[test]
fn the_window_fill_is_the_pane_composited_over_the_background() {
    let theme = values(&[
        ("background", hex(0x000000)),
        ("pane-background", Rgba::from_rgba_hex(0xffffff80)),
    ]);
    let done = complete_mode(&theme, Mode::Dark);
    assert_eq!(done.window_fill, hex(0x808080));
    assert_eq!(complete_mode(&ThemeValues::new(), Mode::Light).window_fill, WHITE);
}

#[test]
fn every_derived_input_completion_writes_is_named_in_the_table() {
    let done = complete_mode(&values(&[("cursor", hex(0x000080))]), Mode::Light);
    for key in done.derived.keys() {
        let public = theme_key(key).is_some();
        let derived = DERIVED_INPUTS.iter().any(|input| input.name == *key);
        assert!(
            public ^ derived,
            "{key} must be a public key or a derived input, not both or neither"
        );
    }
}

/// Completes `theme` in `mode` and asserts every computed pick reaches its target on what
/// it really sits on. A pick whose inputs are all the house's is the house's hand-tuned
/// value, which the contrast checker gates on the real house tokens instead.
fn assert_targets(theme: &ThemeValues, mode: Mode) {
    let done = complete_mode(theme, mode);
    let all: BTreeMap<_, _> = done.inputs().collect();
    let background = all["background"];
    assert!(background.is_opaque() && done.window_fill.is_opaque());
    let computed = |name: &str| {
        let changed = |key: &&str| match theme.get(*key) {
            Some(ThemeValue::Color(color)) => Some(*color) != house_color(key, mode),
            _ => false,
        };
        derived_input(name).reads.iter().any(changed)
    };

    for tint in mixes::STATUS_TINTS.into_iter().filter(|tint| computed(tint.text_input)) {
        let hue = over(all[tint.hue], background);
        let backdrop = mix(hue, background, tint.share.of(mode));
        let ratio = contrast(all[tint.text_input], backdrop);
        assert!(ratio >= TEXT_TARGET, "{} at {ratio:.2}", tint.text_input);
    }
    if computed("portal-text") {
        let portal = all.get("portal").copied().or_else(|| house_color("portal", mode));
        let portal = over(portal.expect("portal has a house value"), background);
        let portal_tint = mix(portal, background, mixes::PORTAL_TINT.of(mode));
        assert!(contrast(all["portal-text"], portal_tint) >= TEXT_TARGET);
    }

    if !theme.contains_key("control-border") {
        let effective = all.get("control-border").copied().unwrap_or_else(|| {
            mix(
                over(all["text"], background),
                background,
                mixes::CONTROL_BORDER_TEXT.of(mode),
            )
        });
        assert!(contrast(effective, background) >= NON_TEXT_TARGET);
    }

    if let Some(cursor) = all.get("cursor").filter(|c| c.is_opaque()) {
        if !theme.contains_key("cursor-text") {
            assert!(contrast(all["cursor-text"], *cursor) >= TEXT_TARGET);
        }
        if !theme.contains_key("selection-cursor-text") {
            assert!(contrast(all["selection-cursor-text"], *cursor) >= TEXT_TARGET);
        }
    }

    if computed("toast-warning-glyph") {
        let surface = over(all["surface"], background);
        let warning = all["warning"];
        let fill = over(mix(warning, surface, mixes::TOAST_TINT.of(mode)), background);
        assert!(contrast(all["toast-warning-glyph"], over(warning, fill)) >= TEXT_TARGET);
    }
}

#[test]
fn the_house_inputs_pick_the_house_values_and_any_change_computes() {
    for mode in Mode::BOTH {
        let house = complete_mode(&ThemeValues::new(), mode);
        for input in DERIVED_INPUTS {
            assert_eq!(house.derived[input.name], input.house(mode), "{}", input.name);
        }
        // Setting an input to its own house value changes nothing.
        let same = values(&[("danger", house_color("danger", mode).unwrap())]);
        assert_eq!(complete_mode(&same, mode).derived, house.derived);
    }
    // A new danger computes the danger text, and leaves the other picks at the house's.
    let theme = values(&[("danger", hex(0xff0000))]);
    let done = complete_mode(&theme, Mode::Light);
    assert_ne!(
        done.derived["danger-text"],
        derived_input("danger-text").house(Mode::Light)
    );
    assert_eq!(
        done.derived["warning-text"],
        derived_input("warning-text").house(Mode::Light)
    );
}

fn any_color() -> impl Strategy<Value = Rgba> {
    (
        any::<u8>(),
        any::<u8>(),
        any::<u8>(),
        prop_oneof![Just(255_u8), any::<u8>()],
    )
        .prop_map(|(r, g, b, a)| Rgba { r, g, b, a })
}

fn any_theme() -> impl Strategy<Value = ThemeValues> {
    let keys = [
        "background",
        "surface",
        "text",
        "text-muted",
        "pane-background",
        "pane-text",
        "cursor",
        "cursor-text",
        "selection-text",
        "selection-cursor-text",
        "success",
        "warning",
        "danger",
        "info",
        "portal",
    ];
    proptest::collection::vec(proptest::option::of(any_color()), keys.len()).prop_map(move |picked| {
        let mut theme = ThemeValues::new();
        for (key, color) in keys.iter().zip(picked) {
            if let Some(mut color) = color {
                if *key == "background" {
                    color.a = 255;
                }
                theme.insert(*key, ThemeValue::Color(color));
            }
        }
        theme
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn every_pick_reaches_its_target_on_any_palette(theme in any_theme()) {
        for mode in Mode::BOTH {
            assert_targets(&theme, mode);
        }
    }
}

#[test]
fn the_house_and_the_built_ins_reach_every_target() {
    use crate::{BuiltInTheme, ResolvedTheme, parse_theme};
    assert_targets(&ThemeValues::new(), Mode::Light);
    assert_targets(&ThemeValues::new(), Mode::Dark);
    for built_in in BuiltInTheme::ALL {
        let resolved = ResolvedTheme::from(&parse_theme(built_in.source()));
        for (mode, values) in [(Mode::Light, &resolved.light), (Mode::Dark, &resolved.dark)] {
            if let Some(values) = values {
                assert_targets(values, mode);
            }
        }
    }
}
