//! The parser, rule by rule: every parse-level problem variant with its line and column,
//! per-key outcomes, and a property test that no input panics it.

use proptest::prelude::*;

use crate::color::Rgba;
use crate::keys::ValueKind;
use crate::parse::{Appearance, KeyOutcome, KeyStatus, ThemeValue, parse_theme};
use crate::problem::{TextPosition, ThemeProblem, ThemeProblemKind, ThemeSection};
use crate::{BuiltInTheme, FontStack, ResolvedTheme};

fn at(line: u32, column: u32) -> Option<TextPosition> {
    Some(TextPosition { line, column })
}

fn problems(source: &str) -> Vec<ThemeProblem> {
    parse_theme(source).problems
}

fn one_problem(source: &str) -> ThemeProblem {
    let mut all = problems(source);
    assert_eq!(all.len(), 1, "{source:?} gave {all:?}");
    all.remove(0)
}

fn s(text: &str) -> String {
    text.to_owned()
}

#[test]
fn a_clean_file_parses_every_kind_of_value() {
    let theme = parse_theme(
        r##"#:schema https://getcmdr.com/theme.schema.json
name = "Mine"
description = "Mostly blue."
author = "test_user_1"
appearance = "dark"
extends = "classic-gray"
background = "#123"
accent = "system"
cursor = "rgba(0, 0, 255, 0.5)"
pane-font = "'SF Mono', monospace"
pane-font-size = 14
pane-font-weight = 0x1F4
"##,
    );
    assert_eq!(theme.problems, []);
    assert_eq!(theme.metadata.name.as_deref(), Some("Mine"));
    assert_eq!(theme.metadata.author.as_deref(), Some("test_user_1"));
    assert_eq!(theme.metadata.appearance, Some(Appearance::Dark));
    assert_eq!(theme.metadata.extends, Some(BuiltInTheme::ClassicGray));
    assert_eq!(
        theme.top.get("background"),
        Some(&ThemeValue::Color(Rgba::from_rgb_hex(0x112233)))
    );
    assert_eq!(theme.top.get("accent"), Some(&ThemeValue::SystemAccent));
    assert_eq!(
        theme.top.get("cursor"),
        Some(&ThemeValue::Color(Rgba::from_rgba_hex(0x0000ff80)))
    );
    let Some(ThemeValue::Font(stack)) = theme.top.get("pane-font") else {
        panic!("pane-font missing");
    };
    assert_eq!(FontStack::to_css(stack), "\"SF Mono\", monospace");
    assert_eq!(theme.top.get("pane-font-size"), Some(&ThemeValue::Integer(14)));
    assert_eq!(theme.top.get("pane-font-weight"), Some(&ThemeValue::Integer(500)));
    assert!(theme.statuses.iter().all(|s| s.outcome == KeyOutcome::Applied));
    assert_eq!(theme.statuses.len(), 11);
}

#[test]
fn built_ins_parse_with_zero_problems_every_key_applied_and_no_extends() {
    for theme in BuiltInTheme::ALL {
        let parsed = parse_theme(theme.source());
        assert_eq!(parsed.problems, [], "{}", theme.id());
        assert!(
            parsed.statuses.iter().all(|s| s.outcome == KeyOutcome::Applied),
            "{}",
            theme.id()
        );
        assert!(parsed.metadata.name.is_some(), "{}", theme.id());
        assert_eq!(parsed.metadata.extends, None, "{}", theme.id());
    }
}

#[test]
fn an_unknown_key_points_at_the_key_and_suggests() {
    assert_eq!(
        one_problem("text = \"#000\"\n  text-mute = \"#666\"\n"),
        ThemeProblem {
            at: at(2, 3),
            kind: ThemeProblemKind::UnknownKey {
                key: s("text-mute"),
                suggestion: Some(s("text-muted")),
            },
        }
    );
    assert_eq!(
        one_problem("wallpaper = \"#000\""),
        ThemeProblem {
            at: at(1, 1),
            kind: ThemeProblemKind::UnknownKey {
                key: s("wallpaper"),
                suggestion: None,
            },
        }
    );
}

#[test]
fn a_bad_value_points_at_the_value() {
    assert_eq!(
        one_problem("text = \"#12\""),
        ThemeProblem {
            at: at(1, 8),
            kind: ThemeProblemKind::BadColor {
                key: s("text"),
                value: s("#12"),
            },
        }
    );
}

#[test]
fn columns_count_characters_after_multibyte_text() {
    // Multibyte keys, comments, and values: every position below would drift if columns
    // counted bytes.
    let source = "# 🎨 théme ✨\n\"🎨\" = 1\ntext = \"nope\"\n[dark]\n\"ключ\" = \"#000\"";
    assert_eq!(
        problems(source),
        [
            ThemeProblem {
                at: at(2, 1),
                kind: ThemeProblemKind::UnknownKey {
                    key: s("🎨"),
                    suggestion: None,
                },
            },
            ThemeProblem {
                at: at(3, 8),
                kind: ThemeProblemKind::BadColor {
                    key: s("text"),
                    value: s("nope"),
                },
            },
            ThemeProblem {
                at: at(5, 1),
                kind: ThemeProblemKind::UnknownKey {
                    key: s("ключ"),
                    suggestion: None,
                },
            },
        ]
    );
    // On the same line: the stray `;` after a four-byte emoji is column 11, where a byte
    // count would say 14.
    let same_line = problems("name = \"🎨\";");
    assert_eq!(same_line[0].kind, ThemeProblemKind::SyntaxProblem);
    assert_eq!(same_line[0].at, at(1, 11));
}

#[test]
fn a_translucent_background_must_be_opaque() {
    assert_eq!(
        one_problem("background = \"#0000aa80\""),
        ThemeProblem {
            at: at(1, 14),
            kind: ThemeProblemKind::MustBeOpaque { key: s("background") },
        }
    );
    assert_eq!(
        one_problem("background = \"transparent\"").kind,
        ThemeProblemKind::MustBeOpaque { key: s("background") }
    );
    // Other keys take alpha.
    assert_eq!(
        problems("pane-background = \"#0000aa80\"\ncursor-unfocused = \"transparent\""),
        []
    );
}

#[test]
fn system_is_an_accent_word_only() {
    assert_eq!(
        one_problem("text = \"system\"").kind,
        ThemeProblemKind::BadColor {
            key: s("text"),
            value: s("system"),
        }
    );
}

#[test]
fn numbers_are_range_checked() {
    for (source, column) in [
        ("pane-font-size = 8", 18),
        ("pane-font-size = 25", 18),
        ("pane-font-size = -3", 18),
    ] {
        assert_eq!(
            one_problem(source),
            ThemeProblem {
                at: at(1, column),
                kind: ThemeProblemKind::OutOfRange {
                    key: s("pane-font-size"),
                    min: 9,
                    max: 24,
                },
            },
            "{source}"
        );
    }
    assert_eq!(
        one_problem("pane-font-weight = 99999999999999999999").kind,
        ThemeProblemKind::OutOfRange {
            key: s("pane-font-weight"),
            min: 100,
            max: 900,
        }
    );
    assert_eq!(problems("pane-font-size = 9\npane-font-weight = 900"), []);
}

#[test]
fn a_value_of_the_wrong_type_says_what_the_key_takes() {
    let cases = [
        ("name = 5", "name", ValueKind::Text),
        ("appearance = \"blue\"", "appearance", ValueKind::Appearance),
        ("extends = 1", "extends", ValueKind::BuiltInId),
        ("text = 0x000000", "text", ValueKind::Color),
        ("background = true", "background", ValueKind::OpaqueColor),
        ("accent = [1, 2]", "accent", ValueKind::AccentColor),
        ("pane-font = 12", "pane-font", ValueKind::FontStack),
        ("pane-font-size = 13.5", "pane-font-size", ValueKind::Integer),
        ("pane-font-size = \"13\"", "pane-font-size", ValueKind::Integer),
        ("light = \"#fff\"", "light", ValueKind::Table),
        ("[background]\nx = 1", "background", ValueKind::OpaqueColor),
    ];
    for (source, key, expected) in cases {
        assert_eq!(
            one_problem(source).kind,
            ThemeProblemKind::BadValue { key: s(key), expected },
            "{source}"
        );
    }
}

#[test]
fn top_level_only_keys_are_refused_inside_a_mode_section() {
    let source = "[dark]\nfont = \"serif\"\nname = \"x\"\n[light.light]\ntext = \"#000\"";
    assert_eq!(
        problems(source),
        [
            ThemeProblem {
                at: at(2, 1),
                kind: ThemeProblemKind::NotAllowedInSection {
                    key: s("font"),
                    section: ThemeSection::Dark,
                },
            },
            ThemeProblem {
                at: at(3, 1),
                kind: ThemeProblemKind::NotAllowedInSection {
                    key: s("name"),
                    section: ThemeSection::Dark,
                },
            },
            ThemeProblem {
                at: at(4, 8),
                kind: ThemeProblemKind::NotAllowedInSection {
                    key: s("light"),
                    section: ThemeSection::Light,
                },
            },
        ]
    );
}

#[test]
fn sub_tables_and_dotted_keys_are_problems_not_panics() {
    // A sub-table under a mode is a key with a table for a value.
    assert_eq!(
        one_problem("[light.foo]\nx = 1").kind,
        ThemeProblemKind::UnknownKey {
            key: s("foo"),
            suggestion: None,
        }
    );
    assert_eq!(
        one_problem("[light.text]\nx = 1").kind,
        ThemeProblemKind::BadValue {
            key: s("text"),
            expected: ValueKind::Color,
        }
    );
    // A dotted key that makes a value key a table.
    assert_eq!(
        one_problem("surface.raised = \"#fff\"").kind,
        ThemeProblemKind::BadValue {
            key: s("surface"),
            expected: ValueKind::Color,
        }
    );
    // `light.text = …` is TOML for `[light] text = …`, so it reads as one.
    let dotted = parse_theme("light.text = \"#000\"");
    assert_eq!(dotted.problems, []);
    assert!(dotted.light.is_some_and(|light| light.contains_key("text")));
}

#[test]
fn extends_takes_built_in_ids_only() {
    for id in ["my-theme", "Retro-Blue", "./other.toml", "cmdr"] {
        let source = format!("extends = \"{id}\"");
        assert_eq!(
            one_problem(&source),
            ThemeProblem {
                at: at(1, 11),
                kind: ThemeProblemKind::UnknownBuiltIn { id: s(id) },
            },
            "{id}"
        );
    }
}

#[test]
fn reserved_file_type_keys_are_checked_but_not_applied() {
    let theme = parse_theme("file-type-image = \"#00ff00\"\n[dark]\nfile-type-image-selected = \"nope\"");
    assert_eq!(
        theme.problems,
        [
            ThemeProblem {
                at: at(1, 1),
                kind: ThemeProblemKind::ReservedKey {
                    key: s("file-type-image"),
                },
            },
            ThemeProblem {
                at: at(3, 28),
                kind: ThemeProblemKind::BadColor {
                    key: s("file-type-image-selected"),
                    value: s("nope"),
                },
            },
        ]
    );
    assert!(theme.top.is_empty());
    assert_eq!(theme.statuses[0].outcome, KeyOutcome::Reserved);
    assert_eq!(theme.statuses[1].outcome, KeyOutcome::Failed);
}

#[test]
fn syntax_problems_point_where_the_parser_stopped_and_the_rest_still_parses() {
    let theme = parse_theme("text = \"#000\"\nsurface = \"#fff\n[dark]\nborder = \"#444\"\nborder = \"#555\"");
    let kinds: Vec<_> = theme.problems.iter().map(|p| (&p.kind, p.at.map(|a| a.line))).collect();
    assert!(
        kinds.iter().all(|(kind, _)| **kind == ThemeProblemKind::SyntaxProblem),
        "{kinds:?}"
    );
    assert!(
        kinds.iter().any(|(_, line)| *line == Some(2)),
        "the unclosed string: {kinds:?}"
    );
    assert!(
        kinds.iter().any(|(_, line)| *line == Some(5)),
        "the duplicate key: {kinds:?}"
    );
    // The key before the slip still applies.
    assert_eq!(theme.top.get("text"), Some(&ThemeValue::Color(Rgba::from_rgb_hex(0))));
}

#[test]
fn injection_attempts_are_refused_and_never_echoed_into_a_value() {
    let source = r##"font = "Arial; } body { display:none"
mono-font = "url(https://example.invalid/x.woff)"
pane-font = "local(Menlo)"
text = "#000; background: url(x)"
surface = "rgb(1,2,3) } body {"
"##;
    let theme = parse_theme(source);
    assert!(theme.top.is_empty(), "{:?}", theme.top);
    assert_eq!(theme.problems.len(), 5);
    assert!(theme.statuses.iter().all(|s| s.outcome == KeyOutcome::Failed));
}

#[test]
fn every_key_gets_a_status_in_its_section() {
    let theme =
        parse_theme("text = \"#000\"\nbogus = 1\n[light]\n  text = \"bad\"\n[dark]\n# ☀️ notes\ntext = \"#fff\"");
    let status = |key: &str, section, outcome, line, column| KeyStatus {
        key: s(key),
        section,
        outcome,
        at: TextPosition { line, column },
    };
    // Each status points at its key, in characters, so the contrast probe can name the line.
    assert_eq!(
        theme.statuses,
        [
            status("text", ThemeSection::Top, KeyOutcome::Applied, 1, 1),
            status("bogus", ThemeSection::Top, KeyOutcome::Failed, 2, 1),
            status("text", ThemeSection::Light, KeyOutcome::Failed, 4, 3),
            status("text", ThemeSection::Dark, KeyOutcome::Applied, 7, 1),
        ]
    );
}

#[test]
fn problems_are_capped_with_a_count_of_the_rest() {
    let source: String = (0..150).map(|i| format!("bogus-{i} = 1\n")).collect();
    let all = problems(&source);
    assert_eq!(all.len(), 101);
    assert_eq!(all[100].kind, ThemeProblemKind::TooManyProblems { omitted: 50 });
    assert_eq!(all[99].at, at(100, 1));
}

#[test]
fn echoed_text_is_capped() {
    let long = "x".repeat(500);
    let ThemeProblemKind::BadColor { value, .. } = one_problem(&format!("text = \"{long}\"")).kind else {
        panic!("expected BadColor");
    };
    assert_eq!(value.chars().count(), 120);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn parsing_never_panics_on_arbitrary_text(source in "\\PC{0,400}") {
        let _ = ResolvedTheme::from(&parse_theme(&source));
    }

    #[test]
    fn parsing_never_panics_on_toml_shaped_text(
        lines in prop::collection::vec(
            prop_oneof![
                "[a-z-]{1,20} = \"[#0-9a-fA-Z(),. ]{0,20}\"",
                "\\[(light|dark|light\\.[a-z]{1,5}|x)\\]",
                "[a-z-]{1,12} = [0-9-]{1,6}",
                "[a-z.]{1,12} = \\{ [a-z]{1,4} = 1 \\}",
                "\\PC{0,30}",
            ],
            0..30,
        )
    ) {
        let source = lines.join("\n");
        let theme = parse_theme(&source);
        for problem in &theme.problems {
            if let Some(at) = problem.at {
                prop_assert!(at.line >= 1 && at.column >= 1);
                prop_assert!(at.line as usize <= source.lines().count().max(1) + 1);
            }
        }
        let _ = ResolvedTheme::from(&theme);
    }
}
