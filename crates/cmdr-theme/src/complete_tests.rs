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
        // The identity hues get their house hues, as derived inputs.
        for key in HOUSE_FILLED_HUES {
            assert_eq!(done.derived.get(key).copied(), house_color(key, mode), "{key}");
        }
        // The pane aliases follow the background and text tokens in the sheet (so increase
        // contrast still lifts the pane text), and the cursor stays the CSS's.
        for absent in [
            "pane-background",
            "pane-text",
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
fn dark_panes_in_a_light_window_get_a_red_for_each_canvas() {
    let pane = hex(0x1e1e1e);
    let theme = values(&[("pane-background", pane), ("pane-text", hex(0xe6e6e6))]);
    let done = complete_mode(&theme, Mode::Light);
    // The panes' red is the house dark red, which reads on the dark pane as is.
    assert_eq!(
        done.set.get("selection-text").copied(),
        house_color("selection-text", Mode::Dark)
    );
    assert!(contrast(done.set["selection-text"], pane) >= TEXT_TARGET);
    // The window's red is the house light red, on the white background.
    assert_eq!(
        done.derived.get("window-selection-text").copied(),
        house_color("selection-text", Mode::Light)
    );
    // Each canvas gets its own ink for the accent's stronger step.
    assert_eq!(done.derived["contrast-ink"], BLACK);
    assert_eq!(done.derived["pane-contrast-ink"], WHITE);
}

#[test]
fn without_pane_keys_the_two_reds_and_the_two_inks_are_one() {
    for (theme, modes) in [
        (ThemeValues::new(), &Mode::BOTH[..]),
        (
            values(&[("background", hex(0x202020)), ("text", hex(0xf0f0f0))]),
            &Mode::BOTH[..],
        ),
        // A theme's own red that reads on the house light canvas (one that doesn't is
        // fitted for the window only).
        (values(&[("selection-text", hex(0x0000aa))]), &[Mode::Light][..]),
    ] {
        for &mode in modes {
            let done = complete_mode(&theme, mode);
            assert_eq!(done.derived["window-selection-text"], done.set["selection-text"]);
            assert_eq!(done.derived["pane-contrast-ink"], done.derived["contrast-ink"]);
        }
    }
}

#[test]
fn a_set_red_that_misses_on_the_window_is_fitted_there_only() {
    let red = hex(0xffa0a0);
    let theme = values(&[("selection-text", red), ("pane-background", hex(0x1e1e1e))]);
    let done = complete_mode(&theme, Mode::Light);
    assert_eq!(done.set["selection-text"], red);
    assert!(contrast(done.derived["window-selection-text"], WHITE) >= SELECTION_FIT_TARGET);
}

#[test]
fn every_input_completion_writes_is_a_key_a_derived_input_or_an_anchor() {
    for theme in [ThemeValues::new(), values(&[("cursor", hex(0x000080))])] {
        let done = complete_mode(&theme, Mode::Light);
        for key in done.derived.keys() {
            let public = theme_key(key).is_some();
            let derived = DERIVED_INPUTS.iter().any(|input| input.name == *key);
            let anchor = HOUSE_ANCHORS.iter().any(|anchor| anchor.name == *key);
            assert_eq!(
                u8::from(public) + u8::from(derived) + u8::from(anchor),
                1,
                "{key} must be exactly one of a public key, a derived input, or an anchor"
            );
        }
    }
}

#[test]
fn every_anchor_reads_only_inputs() {
    for anchor in HOUSE_ANCHORS.iter() {
        for half in Mode::BOTH.into_iter().filter_map(|mode| anchor_half(anchor, mode)) {
            assert!(!half.reads.is_empty(), "{} reads nothing", anchor.name);
            for read in &half.reads {
                let public = theme_key(read).is_some_and(|key| key.kind.is_color());
                assert!(
                    public || derived_input(read).is_some(),
                    "{} reads {read}, which isn't an input",
                    anchor.name
                );
            }
        }
    }
}

#[test]
fn the_house_inputs_write_every_anchor_at_its_house_value() {
    for mode in Mode::BOTH {
        let house = complete_mode(&ThemeValues::new(), mode);
        for anchor in HOUSE_ANCHORS.iter() {
            let want = anchor_half(anchor, mode).map(|half| half.value);
            assert_eq!(
                house.derived.get(anchor.name.as_str()).copied(),
                want,
                "{}",
                anchor.name
            );
        }
        // Setting an input to its own house value changes nothing.
        let same = values(&[("danger", house_color("danger", mode).expect("a house danger"))]);
        assert_eq!(complete_mode(&same, mode), house);
    }
}

#[test]
fn changing_one_input_drops_exactly_the_anchors_that_read_it() {
    let theme = values(&[("danger", hex(0xff0000))]);
    let house = complete_mode(&ThemeValues::new(), Mode::Light);
    let done = complete_mode(&theme, Mode::Light);
    let mut dropped = 0;
    for anchor in HOUSE_ANCHORS.iter() {
        let Some(half) = anchor_half(anchor, Mode::Light) else {
            continue;
        };
        // `danger-text` is a pick that reads `danger`, so it counts too.
        let reads_danger = half
            .reads
            .iter()
            .any(|read| read == "danger" || derived_input(read).is_some_and(|input| input.reads.contains(&"danger")));
        let kept = done.derived.contains_key(anchor.name.as_str());
        assert_eq!(kept, !reads_danger, "{}", anchor.name);
        dropped += usize::from(reads_danger);
    }
    assert!(dropped > 0, "some anchor reads danger");
    // The picks computed either way; only the anchors moved.
    assert_ne!(done.derived["danger-text"], house.derived["danger-text"]);
    assert_eq!(done.derived["warning-text"], house.derived["warning-text"]);
}

#[test]
fn a_derived_input_is_the_houses_while_every_input_its_pick_reads_is() {
    let house = complete_mode(&ThemeValues::new(), Mode::Dark);
    assert!(house.is_house("danger-text", Mode::Dark));
    let theme = values(&[("text", hex(0x00ff00))]);
    let done = complete_mode(&theme, Mode::Dark);
    assert!(!done.is_house("danger-text", Mode::Dark));
    // The toast glyph doesn't read the text, and the filled portal hue is the house's.
    assert!(done.is_house("toast-glyph", Mode::Dark));
    assert!(done.is_house("portal", Mode::Dark));
    assert!(!done.is_house("text", Mode::Dark));
}

/// Completes `theme` in `mode` and asserts every pick reaches its target on what it really
/// sits on. (A token the house anchors hold is the house's hand-tuned value, which the
/// contrast checker gates on the real house tokens instead.)
fn assert_targets(theme: &ThemeValues, mode: Mode) {
    let done = complete_mode(theme, mode);
    let all: BTreeMap<_, _> = done.inputs().collect();
    let background = all["background"];
    assert!(background.is_opaque() && done.window_fill.is_opaque());

    let surface = over(all["surface"], background);
    for tint in mixes::STATUS_TINTS {
        let hue = over(all[tint.hue], background);
        let backdrop = status_text_backdrop(tint, hue, all["text"], background, surface, mode);
        let ratio = contrast(all[tint.text_input], backdrop);
        assert!(ratio >= TEXT_TARGET, "{} at {ratio:.2}", tint.text_input);
    }
    let portal = over(all["portal"], background);
    let portal_tint = mix(portal, background, mixes::PORTAL_TINT.of(mode));
    assert!(contrast(all["portal-text"], portal_tint) >= TEXT_TARGET);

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

    // The window's red reads on the background (fitted, or the theme's own where it reads).
    assert!(contrast(over(all["window-selection-text"], background), background) >= TEXT_TARGET);

    let warning = all["warning"];
    let fill = over(mix(warning, surface, mixes::TOAST_TINT.of(mode)), background);
    assert!(contrast(all["toast-warning-glyph"], over(warning, fill)) >= TEXT_TARGET);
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
