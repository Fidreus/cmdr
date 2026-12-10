//! The font stack grammar: a comma list of family names and generic families, nothing
//! else.
//!
//! A family is a quoted name (`'SF Mono'`, `"Fira Code"`), a bare name of plain words
//! (`Menlo`, `DejaVu Sans Mono`), or a generic family (`monospace`, `ui-monospace`, …).
//! A name may hold letters and digits in any script, spaces, `-`, `_`, and `.`, and
//! nothing that CSS reads as syntax, so `url(`, `local(`, `@font-face`, `;`, `{`, `}`,
//! quotes, and backslashes can't pass. On the way out every named family is re-quoted
//! from the parsed name (`FontStack::to_css`), never echoed from the file.

/// The generic families CSS resolves without a name, each written bare in the output.
const GENERIC_FAMILIES: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "math",
    "emoji",
];

/// Most families a stack may list. Real stacks have three to eight.
const MAX_FAMILIES: usize = 16;
/// Longest family name, in UTF-16 code units: the frontend's `FONT_STACK` (`theme-values.ts` and
/// the ES5 preboot) checks `{1,100}` without the `u` flag, which counts units, so an astral
/// character is two. Counting chars here would pass a name the frontend refuses.
const MAX_NAME_UNITS: usize = 100;

/// One entry of a font stack.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FontFamily {
    /// A generic family keyword, stored lowercase (`monospace`).
    Generic(String),
    /// A named family, as the user spelled it minus the quotes (`SF Mono`).
    Named(String),
}

/// A parsed, validated font stack, in the user's order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FontStack(Vec<FontFamily>);

impl FontStack {
    /// The families, first choice first.
    pub fn families(&self) -> &[FontFamily] {
        &self.0
    }

    /// The canonical CSS value: named families in double quotes, generics bare, joined
    /// by `, ` (`"SF Mono", "Menlo", monospace`).
    pub fn to_css(&self) -> String {
        self.0
            .iter()
            .map(|family| match family {
                FontFamily::Generic(name) => name.clone(),
                FontFamily::Named(name) => format!("\"{name}\""),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Parses a font stack under the grammar above. `None` means it isn't one we take; the
/// caller reports `BadFontStack` with the raw text.
pub(crate) fn parse_font_stack(input: &str) -> Option<FontStack> {
    let mut families = Vec::new();
    for item in input.split(',') {
        families.push(parse_family(item.trim())?);
        if families.len() > MAX_FAMILIES {
            return None;
        }
    }
    Some(FontStack(families))
}

fn parse_family(item: &str) -> Option<FontFamily> {
    let quoted = ['\'', '"']
        .iter()
        .find_map(|&q| item.strip_prefix(q).and_then(|rest| rest.strip_suffix(q)));
    if let Some(name) = quoted {
        let name = name.trim();
        return valid_name(name).then(|| FontFamily::Named(name.to_owned()));
    }
    let lower = item.to_ascii_lowercase();
    if GENERIC_FAMILIES.contains(&lower.as_str()) {
        return Some(FontFamily::Generic(lower));
    }
    // A bare name: CSS reads it as a run of identifiers, so it's words of letters,
    // digits, `-`, and `_` with single spaces between, starting with a letter.
    let bare_ok = item.chars().next().is_some_and(char::is_alphabetic)
        && !item.contains("  ")
        && item
            .chars()
            .all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '_');
    (bare_ok && valid_name(item)).then(|| FontFamily::Named(item.to_owned()))
}

fn valid_name(name: &str) -> bool {
    let units = name.encode_utf16().count();
    (1..=MAX_NAME_UNITS).contains(&units)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn css(input: &str) -> Option<String> {
        parse_font_stack(input).map(|stack| stack.to_css())
    }

    #[test]
    fn stacks_are_requoted_from_the_parsed_names() {
        let cases = [
            ("monospace", "monospace"),
            (
                "ui-monospace, 'SF Mono', Menlo, monospace",
                "ui-monospace, \"SF Mono\", \"Menlo\", monospace",
            ),
            ("\"Fira Code\",MONOSPACE", "\"Fira Code\", monospace"),
            ("DejaVu Sans Mono, sans-serif", "\"DejaVu Sans Mono\", sans-serif"),
            (
                "'Noto Sans JP', 'ヒラギノ角ゴシック', sans-serif",
                "\"Noto Sans JP\", \"ヒラギノ角ゴシック\", sans-serif",
            ),
            ("'Font.Name_v2-x'", "\"Font.Name_v2-x\""),
        ];
        for (input, want) in cases {
            assert_eq!(css(input).as_deref(), Some(want), "{input}");
        }
    }

    #[test]
    fn css_syntax_and_resource_loads_never_pass() {
        let cases = [
            "",
            ",",
            "Menlo,",
            "Arial; } body { display:none",
            "'Arial; } body { display:none'",
            "url(https://example.invalid/f.woff)",
            "'x', url(a)",
            "local(Menlo)",
            "@font-face",
            "'Menlo",
            "'Menlo\"",
            "'Me'nlo'",
            "'back\\slash'",
            "Menlo {",
            "a\"b",
            "''",
            "'   '",
            "9Font",
            "Two  Spaces",
            "Tab\tName",
            "'new\nline'",
            "var(--font-system)",
        ];
        for input in cases {
            assert_eq!(css(input), None, "{input:?} must be refused");
        }
    }

    #[test]
    fn limits_hold() {
        let seventeen = vec!["serif"; MAX_FAMILIES + 1].join(", ");
        assert_eq!(css(&seventeen), None);
        let sixteen = vec!["serif"; MAX_FAMILIES].join(", ");
        assert!(css(&sixteen).is_some());
        let long = format!("'{}'", "a".repeat(MAX_NAME_UNITS + 1));
        assert_eq!(css(&long), None);
    }

    #[test]
    fn a_name_is_measured_in_utf16_units_like_the_frontend_grammar() {
        // U+1D400 (Mathematical Bold Capital A) is one char but two UTF-16 units, and the TS and
        // ES5 `FONT_STACK` `{1,100}` counts units: 51 of them is 51 chars but 102 units.
        let astral = "\u{1D400}";
        assert!(css(&format!("'{}'", astral.repeat(MAX_NAME_UNITS / 2))).is_some());
        assert_eq!(css(&format!("'{}'", astral.repeat(MAX_NAME_UNITS / 2 + 1))), None);
    }
}
