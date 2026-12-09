//! The generated files, each regenerated from `THEME_KEYS` and diffed against its committed
//! copy (as data, so the commit-time JSON formatter can't break it). `CMDR_BLESS_GOLDEN=1`
//! rewrites them. Plus the defaults test: every house value in the table equals the
//! contrast checker's house snapshot for its token.
//!
//! - `apps/website/public/theme.schema.json`: the JSON Schema Taplo validates against.
//! - `apps/website/src/lib/theme-reference.generated.json`: the website's reference data.
//! - `apps/desktop/src/lib/theme/theme-keys.generated.json`: the frontend's only list of
//!   key names.
//! - `scripts/check-a11y-contrast/testdata/builtin-themes.resolved.json`: the completed
//!   inputs the contrast checker seeds (the house, the built-ins, and the edge themes), and
//!   the mixes completion targets, which the checker holds `app-theme.css` to.
//!
//! The crate also READS one generated file it doesn't write: `house-anchors.generated.json`,
//! which the contrast checker derives from `app-theme.css` and the house snapshot
//! (`anchors.rs`). After a sheet change, bless the checker first, then this crate.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::anchors::HOUSE_ANCHORS;
use crate::complete::{DERIVED_INPUTS, Mode, complete_mode};
use crate::keys::RESERVED_FILE_TYPE_PREFIX;
use crate::{BuiltInTheme, HouseDefault, KeyGroup, THEME_KEYS, ThemeKey, ThemePayload, ValueKind, parse_theme};

const SCHEMA_URL: &str = "https://getcmdr.com/theme.schema.json";
const GENERATED_NOTE: &str =
    "Generated from cmdr-theme's key table by its drift tests; rewrite with CMDR_BLESS_GOLDEN=1. Don't edit by hand.";

/// Synthetic themes for the contrast checker's edge sweep: palettes far from the house,
/// so formulas that only work near it show up. They go through the same parse and
/// completion as any theme.
const EDGE_THEMES: [(&str, &str); 4] = [
    (
        "edge-black-and-white",
        r##"
[light]
background = "#ffffff"
surface = "#ffffff"
text = "#000000"
text-muted = "#000000"
border = "#000000"
[dark]
background = "#000000"
surface = "#000000"
text = "#ffffff"
text-muted = "#ffffff"
border = "#ffffff"
"##,
    ),
    (
        "edge-saturated-navy",
        r##"
background = "#000080"
surface = "#0000a0"
text = "#ffffff"
text-muted = "#d0d0ff" # bright enough for the focused cursor's accent wash on a tinted pane
border = "#4040c0"
accent = "#ffff00"
"##,
    ),
    (
        "edge-dark-canvas-in-light-mode",
        r##"
appearance = "light"
[light]
background = "#202020"
surface = "#2a2a2a"
text = "#f0f0f0"
text-muted = "#c4c4c4" # the house dark muted text, for the focused cursor's accent wash on a tinted pane
border = "#505050"
"##,
    ),
    (
        "edge-dark-panes-in-a-light-chrome",
        r##"
pane-background = "#1e1e1e"
pane-text = "#e6e6e6"
"##,
    ),
];

fn repo_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(relative)
}

/// Compares `actual` with the committed file as data, or rewrites it under
/// `CMDR_BLESS_GOLDEN=1`.
fn assert_generated(relative: &str, actual: &Value) {
    let path = repo_path(relative);
    if std::env::var_os("CMDR_BLESS_GOLDEN").is_some() {
        let rendered = serde_json::to_string_pretty(actual).expect("serializes") + "\n";
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("the folder");
        std::fs::write(&path, rendered).expect("the file writes");
        return;
    }
    let committed = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("no {relative}: generate it with CMDR_BLESS_GOLDEN=1"));
    let committed: Value = serde_json::from_str(&committed).expect("the committed file is JSON");
    assert!(
        committed == *actual,
        "{relative} is stale: the key table moved. Rewrite it with CMDR_BLESS_GOLDEN=1 cargo nextest run -p cmdr-theme, and commit the result"
    );
}

fn kind_name(kind: ValueKind) -> Value {
    serde_json::to_value(kind).expect("serializes")
}

fn short_hex(color: crate::Rgba) -> String {
    if color.is_opaque() {
        format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
    } else {
        color.to_hex()
    }
}

// ── The JSON Schema ──

/// The strict color grammar, as a pattern: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`,
/// `rgba()`, and `transparent`. A touch looser than the parser on channel range (0–999);
/// the parser has the last word.
const COLOR_PATTERN: &str = concat!(
    r"^\s*(#([0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})",
    r"|[tT][rR][aA][nN][sS][pP][aA][rR][eE][nN][tT]",
    r"|[rR][gG][bB]\(\s*[0-9]{1,3}\s*,\s*[0-9]{1,3}\s*,\s*[0-9]{1,3}\s*\)",
    r"|[rR][gG][bB][aA]\(\s*[0-9]{1,3}\s*,\s*[0-9]{1,3}\s*,\s*[0-9]{1,3}\s*,\s*(0?\.[0-9]+|0(\.[0-9]*)?|1(\.0*)?)\s*\))\s*$",
);

/// The reserved per-type keys: `file-type-<category>` (and its `-selected` twin, which
/// the same pattern covers).
const FILE_TYPE_PATTERN: &str = "^file-type-[a-z0-9]+(-[a-z0-9]+)*$";

fn value_schema(key: &ThemeKey) -> Value {
    let mut schema = match key.kind {
        ValueKind::Text => json!({ "type": "string" }),
        ValueKind::Appearance => json!({ "enum": ["light", "dark", "system"] }),
        ValueKind::BuiltInId => json!({ "enum": BuiltInTheme::ALL.map(BuiltInTheme::id) }),
        ValueKind::Color | ValueKind::OpaqueColor => json!({ "$ref": "#/$defs/color" }),
        ValueKind::AccentColor => json!({ "anyOf": [{ "$ref": "#/$defs/color" }, { "const": "system" }] }),
        ValueKind::FontStack => json!({ "type": "string", "minLength": 1 }),
        ValueKind::Integer => {
            let (min, max) = key.range.expect("an integer key has a range");
            json!({ "type": "integer", "minimum": min, "maximum": max })
        }
        ValueKind::Table => json!({ "type": "object" }),
    };
    schema["description"] = Value::from(key.doc);
    schema
}

fn reserved_schema() -> Value {
    json!({
        "$ref": "#/$defs/color",
        "description": "Saved for per-type file colors, which come later. Cmdr checks the color but doesn't use it yet."
    })
}

fn schema() -> Value {
    let mut top = Map::new();
    let mut section = Map::new();
    for key in THEME_KEYS {
        top.insert(key.name.to_owned(), value_schema(key));
        if key.allowed_in_mode_sections() {
            section.insert(key.name.to_owned(), value_schema(key));
        }
    }
    for (name, doc) in [
        (
            "light",
            "Colors for light mode only. They override the same keys above.",
        ),
        ("dark", "Colors for dark mode only. They override the same keys above."),
    ] {
        top.insert(
            name.to_owned(),
            json!({ "$ref": "#/$defs/modeSection", "description": doc }),
        );
    }
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": SCHEMA_URL,
        "$comment": GENERATED_NOTE,
        "title": "Cmdr theme",
        "description": "A color theme for Cmdr. Keys you leave out follow the ones you set.",
        "type": "object",
        "properties": top,
        "patternProperties": { FILE_TYPE_PATTERN: reserved_schema() },
        "additionalProperties": false,
        "$defs": {
            "color": {
                "type": "string",
                "pattern": COLOR_PATTERN,
                "description": "A color: #rgb, #rrggbb, #rrggbbaa, rgb(r, g, b), rgba(r, g, b, a), or transparent."
            },
            "modeSection": {
                "type": "object",
                "properties": section,
                "patternProperties": { FILE_TYPE_PATTERN: reserved_schema() },
                "additionalProperties": false
            }
        }
    })
}

#[test]
fn the_json_schema_matches_the_key_table() {
    assert_generated("apps/website/public/theme.schema.json", &schema());
}

#[test]
fn the_schema_pattern_covers_the_reserved_prefix() {
    assert!(FILE_TYPE_PATTERN.starts_with(&format!("^{RESERVED_FILE_TYPE_PREFIX}")));
}

// ── The website reference data ──

fn house_default(house: HouseDefault) -> Value {
    match house {
        HouseDefault::None => Value::Null,
        HouseDefault::Colors { light, dark } => {
            json!({ "type": "colors", "light": short_hex(light), "dark": short_hex(dark) })
        }
        HouseDefault::Hue { light, dark } => {
            json!({ "type": "hue", "light": short_hex(light), "dark": short_hex(dark) })
        }
        HouseDefault::AppColor { .. } => json!({ "type": "appColor" }),
        HouseDefault::Unset => json!({ "type": "unset" }),
        HouseDefault::PlatformFont => json!({ "type": "platformFont" }),
        HouseDefault::Number(value) => json!({ "type": "number", "value": value }),
    }
}

fn reference() -> Value {
    let keys: Vec<Value> = THEME_KEYS
        .iter()
        .map(|key| {
            json!({
                "key": key.name,
                "group": serde_json::to_value(key.group).expect("serializes"),
                "valueKind": kind_name(key.kind),
                "modeSections": key.allowed_in_mode_sections(),
                "default": house_default(key.house),
                "range": key.range.map(|(min, max)| json!([min, max])),
                "doc": key.doc,
            })
        })
        .collect();
    let built_ins: Vec<Value> = BuiltInTheme::ALL
        .iter()
        .map(|theme| {
            let parsed = parse_theme(theme.source());
            json!({
                "id": theme.id(),
                "name": parsed.metadata.name,
                "description": parsed.metadata.description,
                "source": theme.source(),
            })
        })
        .collect();
    json!({
        "$comment": GENERATED_NOTE,
        "schemaUrl": SCHEMA_URL,
        "reservedPrefix": RESERVED_FILE_TYPE_PREFIX,
        "keys": keys,
        "builtIns": built_ins,
    })
}

#[test]
fn the_website_reference_matches_the_key_table() {
    assert_generated("apps/website/src/lib/theme-reference.generated.json", &reference());
}

// ── The desktop key file ──

fn desktop_keys() -> Value {
    let public = THEME_KEYS
        .iter()
        .filter(|key| key.group != KeyGroup::Metadata)
        .map(|key| {
            json!({
                "key": key.name,
                "input": key.theme_input(),
                "cssToken": key.css_token,
                "type": if key.kind.is_color() { "color" } else { "font" },
                "valueKind": kind_name(key.kind),
                "public": true,
            })
        });
    let derived = DERIVED_INPUTS.iter().map(|input| {
        json!({
            "key": input.name,
            "input": format!("--theme-{}", input.name),
            "cssToken": input.css_token,
            "type": "color",
            "valueKind": kind_name(ValueKind::Color),
            "public": false,
        })
    });
    let anchors = HOUSE_ANCHORS.iter().map(|anchor| {
        json!({
            "key": anchor.name,
            "input": format!("--theme-{}", anchor.name),
            "cssToken": anchor.token,
            "type": "color",
            "valueKind": kind_name(ValueKind::Color),
            "public": false,
        })
    });
    json!({ "$comment": GENERATED_NOTE, "keys": public.chain(derived).chain(anchors).collect::<Vec<_>>() })
}

#[test]
fn the_desktop_key_file_matches_the_key_table() {
    assert_generated("apps/desktop/src/lib/theme/theme-keys.generated.json", &desktop_keys());
}

// ── The contrast checker's seeded inputs ──

/// One theme's entry: per mode, the completed inputs (the payload's) and the mixes
/// completion targets (`tints`, by token without `--`).
fn resolved_entry(theme: &crate::ResolvedTheme) -> Value {
    let payload = ThemePayload::from(theme);
    let (mut inputs, mut tints) = (Map::new(), Map::new());
    for (name, mode, half, values) in [
        ("light", Mode::Light, &payload.light, &theme.light),
        ("dark", Mode::Dark, &payload.dark, &theme.dark),
    ] {
        if let (Some(half), Some(values)) = (half, values) {
            inputs.insert(name.to_owned(), json!(half.inputs));
            let mixes: Map<String, Value> = complete_mode(values, mode)
                .tints
                .iter()
                .map(|(token, color)| (token.trim_start_matches("--").to_owned(), Value::from(color.to_hex())))
                .collect();
            tints.insert(name.to_owned(), Value::Object(mixes));
        }
    }
    json!({ "appearance": payload.appearance, "inputs": inputs, "tints": tints })
}

fn resolved_themes() -> Value {
    let mut themes = Map::new();
    let house = crate::ResolvedTheme {
        light: Some(crate::ThemeValues::new()),
        dark: Some(crate::ThemeValues::new()),
        ..crate::ResolvedTheme::default()
    };
    themes.insert("house".to_owned(), resolved_entry(&house));
    for theme in BuiltInTheme::ALL {
        let parsed = parse_theme(theme.source());
        themes.insert(
            theme.id().to_owned(),
            resolved_entry(&crate::ResolvedTheme::from(&parsed)),
        );
    }
    for (id, source) in EDGE_THEMES {
        let parsed = parse_theme(source);
        assert!(parsed.problems.is_empty(), "{id}: {:?}", parsed.problems);
        themes.insert(id.to_owned(), resolved_entry(&crate::ResolvedTheme::from(&parsed)));
    }
    json!({ "$comment": GENERATED_NOTE, "themes": themes })
}

#[test]
fn the_checkers_seeded_inputs_match_completion() {
    assert_generated(
        "scripts/check-a11y-contrast/testdata/builtin-themes.resolved.json",
        &resolved_themes(),
    );
}

// ── The house values against the house snapshot ──

#[test]
fn every_house_color_in_the_table_equals_the_house_snapshot() {
    let golden = house_snapshot();
    let mut checked = 0;
    for key in THEME_KEYS {
        // Only `Colors` are the token's own resolved value; hues, the app color, and the
        // unset cursor text aren't (see `HouseDefault`).
        let HouseDefault::Colors { light, dark } = key.house else {
            continue;
        };
        let token = key.css_token.expect("a color key has a token");
        let values = &golden["tokens"][token.trim_start_matches("--")]["values"];
        assert_eq!(values["light"], light.to_hex(), "{} ({token}), light", key.name);
        assert_eq!(values["dark"], dark.to_hex(), "{} ({token}), dark", key.name);
        checked += 1;
    }
    assert_eq!(checked, 35, "the table's `Colors` keys");
}

fn house_snapshot() -> Value {
    let path = repo_path("scripts/check-a11y-contrast/testdata/house-snapshot.golden.json");
    serde_json::from_str(&std::fs::read_to_string(&path).expect("the house snapshot")).expect("the snapshot is JSON")
}
