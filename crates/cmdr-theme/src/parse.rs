//! A theme file's TOML, read into typed values per section, with a status per key and a
//! problem (line and column) for everything that didn't make it.
//!
//! Parsing never fails as a whole: a syntax slip is a problem, and the keys the TOML
//! parser recovered around it still count. That's what lets the host keep a broken key's
//! last good value while the keys that parse apply over it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use toml::Spanned;
use toml::de::{DeTable, DeValue};

use crate::builtin::BuiltInTheme;
use crate::color::{Rgba, parse_color};
use crate::font::{FontStack, parse_font_stack};
use crate::keys::{ThemeKey, ValueKind, is_reserved_file_type_key, theme_key};
use crate::position::LineIndex;
use crate::problem::{TextPosition, ThemeProblem, ThemeProblemKind, ThemeSection};
use crate::suggest::suggest_key;

/// Most problems one parse reports; past it, one `TooManyProblems` says how many more.
const MAX_PROBLEMS: usize = 100;
/// Longest raw value or key a problem echoes back, in characters.
const MAX_ECHO_CHARS: usize = 120;

/// A key's value, validated and canonical.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeValue {
    /// A color.
    Color(Rgba),
    /// `accent = "system"`: follow the OS accent.
    SystemAccent,
    /// A font stack.
    Font(FontStack),
    /// A whole number, already range-checked.
    Integer(u16),
}

/// The app's light or dark appearance a theme asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Appearance {
    /// Force light.
    Light,
    /// Force dark.
    Dark,
    /// Follow the `theme.mode` setting (the default).
    #[default]
    System,
}

/// What became of one key the file wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum KeyOutcome {
    /// Valid; it's in the parsed theme.
    Applied,
    /// Not valid (a problem says why); the host keeps its last good value.
    Failed,
    /// A reserved `file-type-*` key: checked, not applied.
    Reserved,
}

/// One key the file wrote, where, and what became of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct KeyStatus {
    /// The key as written.
    pub key: String,
    /// The section it's in.
    pub section: ThemeSection,
    /// What became of it.
    pub outcome: KeyOutcome,
    /// Where the key is (its first character): the contrast probe points a pair at the keys
    /// that feed it.
    pub at: TextPosition,
}

/// The metadata keys a file set (all top level).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ThemeMetadata {
    /// `name`.
    pub name: Option<String>,
    /// `description`.
    pub description: Option<String>,
    /// `author`.
    pub author: Option<String>,
    /// `appearance`.
    pub appearance: Option<Appearance>,
    /// `extends`.
    pub extends: Option<BuiltInTheme>,
}

/// Values by key name (the table's `&'static` names).
pub type ThemeValues = BTreeMap<&'static str, ThemeValue>;

/// A theme file, layer by layer as written: before `extends` and the mode merge
/// (`ResolvedTheme::from`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedTheme {
    /// The metadata keys.
    pub metadata: ThemeMetadata,
    /// Top-level colors and fonts.
    pub top: ThemeValues,
    /// `[light]`'s colors; `None` when the file has no `[light]`.
    pub light: Option<ThemeValues>,
    /// `[dark]`'s colors; `None` when the file has no `[dark]`.
    pub dark: Option<ThemeValues>,
    /// Every key the file wrote, in file order.
    pub statuses: Vec<KeyStatus>,
    /// Every problem, in file order.
    pub problems: Vec<ThemeProblem>,
}

/// Parses a theme file. Never panics and never fails as a whole: whatever doesn't make it
/// is a problem in the result.
pub fn parse_theme(source: &str) -> ParsedTheme {
    let lines = LineIndex::new(source);
    let (document, errors) = DeTable::parse_recoverable(source);
    let mut parser = Parser {
        lines: &lines,
        theme: ParsedTheme::default(),
        positioned: Vec::new(),
    };

    for error in errors {
        let offset = error.span().map_or(0, |span| span.start);
        parser.problem(offset, ThemeProblemKind::SyntaxProblem);
    }

    let mut entries: Vec<_> = document.get_ref().iter().collect();
    entries.sort_by_key(|(key, _)| key.span().start);
    for (key, value) in entries {
        match key.get_ref().as_ref() {
            name @ ("light" | "dark") => {
                let section = if name == "light" {
                    ThemeSection::Light
                } else {
                    ThemeSection::Dark
                };
                match value.get_ref() {
                    DeValue::Table(table) => parser.section(section, table),
                    _ => parser.fail(
                        key,
                        ThemeSection::Top,
                        value.span().start,
                        ThemeProblemKind::BadValue {
                            key: name.to_owned(),
                            expected: ValueKind::Table,
                        },
                    ),
                }
            }
            _ => parser.entry(ThemeSection::Top, key, value),
        }
    }
    parser.finish()
}

struct Parser<'s, 'l> {
    lines: &'l LineIndex<'s>,
    theme: ParsedTheme,
    /// Problems with the byte offset they point at, sorted into file order at the end.
    positioned: Vec<(usize, ThemeProblemKind)>,
}

type Key<'i> = Spanned<std::borrow::Cow<'i, str>>;

impl Parser<'_, '_> {
    fn section(&mut self, section: ThemeSection, table: &DeTable<'_>) {
        // A section that exists, even empty or all broken, marks its mode present.
        let values = if section == ThemeSection::Light {
            &mut self.theme.light
        } else {
            &mut self.theme.dark
        };
        values.get_or_insert_with(BTreeMap::new);
        let mut entries: Vec<_> = table.iter().collect();
        entries.sort_by_key(|(key, _)| key.span().start);
        for (key, value) in entries {
            self.entry(section, key, value);
        }
    }

    fn entry(&mut self, section: ThemeSection, key: &Key<'_>, value: &Spanned<DeValue<'_>>) {
        let name: &str = key.get_ref();
        let key_at = key.span().start;
        let value_at = value.span().start;

        let Some(theme_key) = theme_key(name) else {
            if is_reserved_file_type_key(name) {
                match self.color(name, ValueKind::Color, value) {
                    Ok(_) => {
                        self.status(name, key_at, section, KeyOutcome::Reserved);
                        self.problem(key_at, ThemeProblemKind::ReservedKey { key: echo(name) });
                    }
                    Err(problem) => self.fail(key, section, value_at, problem),
                }
                return;
            }
            let not_allowed = section != ThemeSection::Top && (name == "light" || name == "dark");
            let problem = if not_allowed {
                ThemeProblemKind::NotAllowedInSection {
                    key: echo(name),
                    section,
                }
            } else {
                ThemeProblemKind::UnknownKey {
                    key: echo(name),
                    suggestion: suggest_key(name, section).map(str::to_owned),
                }
            };
            self.fail(key, section, key_at, problem);
            return;
        };

        if section != ThemeSection::Top && !theme_key.allowed_in_mode_sections() {
            let problem = ThemeProblemKind::NotAllowedInSection {
                key: echo(name),
                section,
            };
            self.fail(key, section, key_at, problem);
            return;
        }

        match self.value(theme_key, value) {
            Ok(parsed) => {
                self.status(name, key_at, section, KeyOutcome::Applied);
                self.store(theme_key, section, parsed);
            }
            Err(problem) => self.fail(key, section, value_at, problem),
        }
    }

    fn value(&self, key: &'static ThemeKey, value: &Spanned<DeValue<'_>>) -> Result<Parsed, ThemeProblemKind> {
        let bad_value = || ThemeProblemKind::BadValue {
            key: key.name.to_owned(),
            expected: key.kind,
        };
        match key.kind {
            ValueKind::Text => value
                .get_ref()
                .as_str()
                .map(|text| Parsed::Text(text.to_owned()))
                .ok_or_else(bad_value),
            ValueKind::Appearance => match value.get_ref().as_str() {
                Some("light") => Ok(Parsed::Appearance(Appearance::Light)),
                Some("dark") => Ok(Parsed::Appearance(Appearance::Dark)),
                Some("system") => Ok(Parsed::Appearance(Appearance::System)),
                _ => Err(bad_value()),
            },
            ValueKind::BuiltInId => {
                let id = value.get_ref().as_str().ok_or_else(bad_value)?;
                BuiltInTheme::from_id(id)
                    .map(Parsed::BuiltIn)
                    .ok_or_else(|| ThemeProblemKind::UnknownBuiltIn { id: echo(id) })
            }
            ValueKind::Color | ValueKind::AccentColor | ValueKind::OpaqueColor => {
                self.color(key.name, key.kind, value).map(Parsed::Value)
            }
            ValueKind::FontStack => {
                let text = value.get_ref().as_str().ok_or_else(bad_value)?;
                parse_font_stack(text)
                    .map(|stack| Parsed::Value(ThemeValue::Font(stack)))
                    .ok_or_else(|| ThemeProblemKind::BadFontStack {
                        key: key.name.to_owned(),
                        value: echo(text),
                    })
            }
            ValueKind::Integer => {
                let DeValue::Integer(integer) = value.get_ref() else {
                    return Err(bad_value());
                };
                let (min, max) = key.range.unwrap_or((0, u16::MAX));
                let out_of_range = || ThemeProblemKind::OutOfRange {
                    key: key.name.to_owned(),
                    min,
                    max,
                };
                let digits = integer.as_str().replace('_', "");
                let number = i64::from_str_radix(&digits, integer.radix()).map_err(|_| out_of_range())?;
                u16::try_from(number)
                    .ok()
                    .filter(|n| (min..=max).contains(n))
                    .map(|n| Parsed::Value(ThemeValue::Integer(n)))
                    .ok_or_else(out_of_range)
            }
            ValueKind::Table => Err(bad_value()),
        }
    }

    /// A color value of `kind`, for a table key or a reserved `file-type-*` one.
    fn color(&self, name: &str, kind: ValueKind, value: &Spanned<DeValue<'_>>) -> Result<ThemeValue, ThemeProblemKind> {
        let Some(text) = value.get_ref().as_str() else {
            return Err(ThemeProblemKind::BadValue {
                key: echo(name),
                expected: kind,
            });
        };
        if kind == ValueKind::AccentColor && text == "system" {
            return Ok(ThemeValue::SystemAccent);
        }
        let Some(color) = parse_color(text) else {
            return Err(ThemeProblemKind::BadColor {
                key: echo(name),
                value: echo(text),
            });
        };
        if kind == ValueKind::OpaqueColor && !color.is_opaque() {
            return Err(ThemeProblemKind::MustBeOpaque { key: echo(name) });
        }
        Ok(ThemeValue::Color(color))
    }

    fn store(&mut self, key: &'static ThemeKey, section: ThemeSection, parsed: Parsed) {
        let metadata = &mut self.theme.metadata;
        match parsed {
            Parsed::Text(text) => match key.name {
                "name" => metadata.name = Some(text),
                "description" => metadata.description = Some(text),
                _ => metadata.author = Some(text),
            },
            Parsed::Appearance(appearance) => metadata.appearance = Some(appearance),
            Parsed::BuiltIn(theme) => metadata.extends = Some(theme),
            Parsed::Value(value) => {
                let values = match section {
                    ThemeSection::Top => Some(&mut self.theme.top),
                    ThemeSection::Light => self.theme.light.as_mut(),
                    ThemeSection::Dark => self.theme.dark.as_mut(),
                };
                if let Some(values) = values {
                    values.insert(key.name, value);
                }
            }
        }
    }

    fn fail(&mut self, key: &Key<'_>, section: ThemeSection, at: usize, problem: ThemeProblemKind) {
        self.status(key.get_ref(), key.span().start, section, KeyOutcome::Failed);
        self.problem(at, problem);
    }

    fn status(&mut self, key: &str, key_at: usize, section: ThemeSection, outcome: KeyOutcome) {
        self.theme.statuses.push(KeyStatus {
            key: echo(key),
            section,
            outcome,
            at: self.lines.position(key_at),
        });
    }

    fn problem(&mut self, at: usize, kind: ThemeProblemKind) {
        self.positioned.push((at, kind));
    }

    fn finish(mut self) -> ParsedTheme {
        // Stable, so two problems at one spot keep the order they were found in.
        self.positioned.sort_by_key(|(at, _)| *at);
        let omitted = self.positioned.len().saturating_sub(MAX_PROBLEMS);
        self.positioned.truncate(MAX_PROBLEMS);
        let lines = self.lines;
        self.theme.problems = self
            .positioned
            .into_iter()
            .map(|(at, kind)| ThemeProblem {
                at: Some(lines.position(at)),
                kind,
            })
            .collect();
        if omitted > 0 {
            self.theme.problems.push(ThemeProblem {
                at: None,
                kind: ThemeProblemKind::TooManyProblems {
                    omitted: u32::try_from(omitted).unwrap_or(u32::MAX),
                },
            });
        }
        self.theme
    }
}

/// A validated value before it's filed under metadata or a section.
enum Parsed {
    Text(String),
    Appearance(Appearance),
    BuiltIn(BuiltInTheme),
    Value(ThemeValue),
}

/// A key or value from the file, capped so one problem can't carry a megabyte.
fn echo(text: &str) -> String {
    match text.char_indices().nth(MAX_ECHO_CHARS) {
        Some((cut, _)) => text[..cut].to_owned(),
        None => text.to_owned(),
    }
}
