//! The theme host's state: what's selected, what paints, the last good theme, the policy's pins,
//! the frontend's support, and the native fills. Pure of Tauri (it takes a data dir, a setting
//! value, and window labels), so every rule here is a unit test; `mod.rs` wires it to the app.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::LazyLock;

use cmdr_theme::{
    Appearance, KeyStatus, ResolvedTheme, ThemePayload, ThemeProblem, ThemeProblemKind, ThemeValues, parse_theme,
};
use serde::{Deserialize, Serialize};

use super::fill::{Fills, ThemeSupport};
use super::folder::{NotLocated, locate, themes_folder};
use super::last_good::{self, LastGood};
use super::read::read_theme;
use super::selection::{PolicyPins, Selection};
use super::watch::WatchSpec;

/// The theme every window applies: `get_active_theme` returns it and `cmdr-theme-changed`
/// carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ActiveTheme {
    /// The `theme.active` value this answers (`cmdr`, `retro-blue`, `file:blue.toml`).
    pub selection: String,
    /// What paints, completed. `None` is the house look. For a file that can't be read right
    /// now, this is its last good theme. Its `statuses` and `problems` are the latest parse's
    /// (empty when the file didn't read).
    pub payload: Option<ThemePayload>,
    /// What the host found reading the selection (the file-level problems: a missing file, an
    /// unknown built-in, a file too large), beside the payload's parse problems.
    pub problems: Vec<ThemeProblem>,
    /// The theme sets `accent`, and the organization's policy pins `appearance.appColor`: the
    /// policy wins.
    pub accent_overridden: bool,
    /// The theme forces `appearance`, and the organization's policy pins `theme.mode`: the
    /// policy wins.
    pub appearance_overridden: bool,
}

impl ActiveTheme {
    /// The house look, answering `selection`.
    pub fn house(selection: &str) -> Self {
        Self {
            selection: selection.to_owned(),
            payload: None,
            problems: Vec::new(),
            accent_overridden: false,
            appearance_overridden: false,
        }
    }
}

/// Light or dark, for the native fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
}

/// The house look's completed payload: its `window_fill` per mode is the fill a themed window
/// goes back to.
static HOUSE_PAYLOAD: LazyLock<ThemePayload> = LazyLock::new(|| {
    ThemePayload::from(&ResolvedTheme {
        light: Some(ThemeValues::new()),
        dark: Some(ThemeValues::new()),
        ..ResolvedTheme::default()
    })
});

/// A read's outcome before it becomes an [`ActiveTheme`].
struct Outcome {
    /// What paints.
    painted: Option<ResolvedTheme>,
    /// The parse this read made, if it parsed.
    parse: Option<(Vec<KeyStatus>, Vec<ThemeProblem>)>,
    /// The host's own problems.
    problems: Vec<ThemeProblem>,
}

impl Outcome {
    fn painted(painted: Option<ResolvedTheme>) -> Self {
        Self {
            painted,
            parse: None,
            problems: Vec::new(),
        }
    }

    fn problem(painted: Option<ResolvedTheme>, kind: ThemeProblemKind) -> Self {
        Self {
            problems: vec![ThemeProblem { at: None, kind }],
            ..Self::painted(painted)
        }
    }
}

/// See the module docs.
#[derive(Debug)]
pub struct ThemeHost {
    data_dir: PathBuf,
    /// Whether a selection was read yet: the first read is the startup read, where a missing file
    /// is `MissingAtStartup` (status line only) rather than `FileMissing`.
    started: bool,
    /// The last good theme, for the current selection only.
    last_good: Option<LastGood>,
    pins: PolicyPins,
    /// `None` until the main window reports: no fills and no watcher before that.
    support: Option<ThemeSupport>,
    fills: Fills,
    /// The merged theme that paints, for the starter file.
    painted: Option<ResolvedTheme>,
    current: ActiveTheme,
}

impl ThemeHost {
    pub fn new(data_dir: PathBuf, pins: PolicyPins) -> Self {
        Self {
            data_dir,
            started: false,
            last_good: None,
            pins,
            support: None,
            fills: Fills::default(),
            painted: None,
            current: ActiveTheme::house(super::selection::HOUSE),
        }
    }

    /// Whether the startup read happened.
    pub const fn started(&self) -> bool {
        self.started
    }

    /// The theme every window applies.
    pub const fn active(&self) -> &ActiveTheme {
        &self.current
    }

    /// The merged theme that paints (`None` for the house look), for the starter file.
    pub const fn painted(&self) -> Option<&ResolvedTheme> {
        self.painted.as_ref()
    }

    /// The app data dir the host reads from.
    pub fn data_dir(&self) -> &std::path::Path {
        &self.data_dir
    }

    /// Reads the selection `value` (the `theme.active` setting, through the policy) and makes it
    /// the active theme. Blocking: file reads, a possible retry, the last good write.
    pub fn select(&mut self, value: &str) -> &ActiveTheme {
        let startup = !self.started;
        self.started = true;
        if !self.last_good.as_ref().is_some_and(|lg| lg.belongs_to(value)) {
            self.last_good = last_good::load(&self.data_dir).filter(|lg| lg.belongs_to(value));
        }
        let outcome = match Selection::parse(value) {
            Selection::House => {
                self.forget_last_good();
                Outcome::painted(None)
            }
            Selection::BuiltIn(theme) => {
                self.forget_last_good();
                let parsed = parse_theme(theme.source());
                Outcome {
                    painted: Some(ResolvedTheme::from(&parsed)),
                    parse: Some((parsed.statuses, parsed.problems)),
                    problems: Vec::new(),
                }
            }
            Selection::UnknownBuiltIn(id) => {
                self.forget_last_good();
                Outcome::problem(None, ThemeProblemKind::UnknownBuiltIn { id })
            }
            Selection::BadFileName(_) => Outcome::problem(self.last_good_theme(), ThemeProblemKind::NotAFile),
            Selection::File(name) => self.read_file(&name, value, startup),
        };

        let payload = outcome.painted.as_ref().map(|painted| {
            let payload = ThemePayload::from(painted);
            match outcome.parse {
                Some((statuses, problems)) => ThemePayload {
                    statuses,
                    problems,
                    ..payload
                },
                None => payload,
            }
        });
        self.painted = outcome.painted;
        self.current = ActiveTheme {
            selection: value.to_owned(),
            payload,
            problems: outcome.problems,
            accent_overridden: false,
            appearance_overridden: false,
        };
        self.mark_overrides();
        &self.current
    }

    fn read_file(&mut self, name: &str, value: &str, startup: bool) -> Outcome {
        let last = self.last_good_theme();
        let gone = if startup {
            ThemeProblemKind::MissingAtStartup
        } else {
            ThemeProblemKind::FileMissing
        };
        let path = match locate(&themes_folder(&self.data_dir), name) {
            Ok(path) => path,
            Err(NotLocated::FolderMissing) => return Outcome::problem(last, ThemeProblemKind::FolderMissing),
            Err(NotLocated::Missing) => return Outcome::problem(last, gone),
            Err(NotLocated::NotAFile) => return Outcome::problem(last, ThemeProblemKind::NotAFile),
        };
        let parsed = match read_theme(&path) {
            Ok(parsed) => parsed,
            Err(ThemeProblemKind::FileMissing) => return Outcome::problem(last, gone),
            Err(kind) => return Outcome::problem(last, kind),
        };
        let merged = last_good::merge(&parsed, last.as_ref());
        let newest = LastGood {
            selection: value.to_owned(),
            theme: merged.clone(),
        };
        if self.last_good.as_ref() != Some(&newest) {
            if let Err(e) = last_good::save(&self.data_dir, &newest) {
                log::warn!(target: "themes", "Couldn't keep the last good theme for the next launch: {e}");
            }
            self.last_good = Some(newest);
        }
        Outcome {
            painted: Some(merged),
            parse: Some((parsed.statuses, parsed.problems)),
            problems: Vec::new(),
        }
    }

    fn last_good_theme(&self) -> Option<ResolvedTheme> {
        self.last_good.as_ref().map(|lg| lg.theme.clone())
    }

    fn forget_last_good(&mut self) {
        self.last_good = None;
        last_good::clear(&self.data_dir);
    }

    /// The organization's pins, as the policy holds them now; the active theme's override marks
    /// follow at once.
    pub fn set_pins(&mut self, pins: PolicyPins) {
        self.pins = pins;
        self.mark_overrides();
    }

    fn mark_overrides(&mut self) {
        let (accent, appearance) = match &self.painted {
            Some(theme) => {
                let sets_accent = [&theme.light, &theme.dark]
                    .into_iter()
                    .flatten()
                    .any(|mode| mode.contains_key("accent"));
                (sets_accent, theme.appearance != Appearance::System)
            }
            None => (false, false),
        };
        self.current.accent_overridden = accent && self.pins.app_color;
        self.current.appearance_overridden = appearance && self.pins.mode;
    }

    /// The frontend's report. Returns whether it changed.
    pub fn set_support(&mut self, support: ThemeSupport) -> bool {
        self.support.replace(support) != Some(support)
    }

    /// What the watcher should watch now, if anything: the selected file's folder (and a symlink
    /// target's), while a file theme is selected, its folder exists, and the webview can paint
    /// themes at all. Forced colors don't stop it: the frontend only pauses the theme, and the
    /// author's saves should be current when they end. Blocking: it looks at the folder.
    pub fn watch_spec(&self) -> Option<WatchSpec> {
        if !self.support?.color_mix {
            return None;
        }
        let Selection::File(name) = Selection::parse(&self.current.selection) else {
            return None;
        };
        let folder = dunce::canonicalize(themes_folder(&self.data_dir))
            .ok()
            .filter(|folder| folder.is_dir())?;
        // A file still missing keeps the watch on the folder: it's picked up when it appears.
        let target = locate(&folder, &name).ok().filter(|target| {
            let named = target
                .file_name()
                .and_then(|file| file.to_str())
                .is_some_and(|file| file.to_lowercase() == name.to_lowercase());
            !named || target.parent() != Some(folder.as_path())
        });
        Some(WatchSpec {
            selection: self.current.selection.clone(),
            folder,
            name,
            target,
        })
    }

    /// The watcher saw the selected file move to `new_name`: the active theme says it was renamed
    /// (status line only, the selection doesn't follow) rather than gone.
    pub fn mark_renamed(&mut self, new_name: &str) {
        for problem in &mut self.current.problems {
            if problem.kind == ThemeProblemKind::FileMissing {
                problem.kind = ThemeProblemKind::FileRenamed {
                    new_name: new_name.to_owned(),
                };
            }
        }
    }

    /// Which mode the fills follow: the theme's forced `appearance`, else the app's own
    /// (`system_dark`, what the main window shows). A policy pin on `theme.mode` makes a forcing
    /// theme `system`, as the frontend's `effectiveAppearance` does, so the fill matches the page.
    pub fn mode(&self, system_dark: bool) -> Mode {
        let appearance = match &self.current.payload {
            Some(payload) if !self.current.appearance_overridden => payload.appearance,
            _ => Appearance::System,
        };
        match appearance {
            Appearance::Light => Mode::Light,
            Appearance::Dark => Mode::Dark,
            Appearance::System if system_dark => Mode::Dark,
            Appearance::System => Mode::Light,
        }
    }

    /// The theme's opaque native fill in `mode`, when a theme paints there: support is known and
    /// allows it, and the theme has a payload for that mode (a one-mode theme in its missing mode
    /// is the house look).
    pub fn theme_fill(&self, mode: Mode) -> Option<String> {
        if !self.support?.paints_themes() {
            return None;
        }
        let payload = self.current.payload.as_ref()?;
        let mode_payload = match mode {
            Mode::Light => payload.light.as_ref(),
            Mode::Dark => payload.dark.as_ref(),
        }?;
        Some(mode_payload.window_fill.clone())
    }

    /// An opener's report that window `label` opened `opaque` or not (`set_window_material`),
    /// with the theme fill it painted at creation (`#rrggbbaa`, `None` for the house fill). It's
    /// recorded as the opener says, not as the host's theme is now: the theme may have moved
    /// between the opener's read and this report, and the next plan repaints a stale one. A
    /// malformed fill counts as none. From here on, the window's fill is Rust's.
    pub fn report_window(&mut self, label: &str, opaque: bool, creation_fill: Option<&str>) {
        let creation_fill = creation_fill
            .filter(|hex| super::fill::channels(hex).is_some())
            .map(str::to_ascii_lowercase);
        self.fills.report(label, opaque, creation_fill.as_deref());
    }

    /// The fills to paint on the open windows `labels` in `mode`. Nothing while support is
    /// unknown: the frontend hasn't said whether a theme can paint at all.
    pub fn plan_fills(&mut self, labels: &BTreeSet<String>, mode: Mode) -> Vec<(String, String)> {
        if self.support.is_none() {
            return Vec::new();
        }
        let target = self.theme_fill(mode);
        let house = match mode {
            Mode::Light => HOUSE_PAYLOAD.light.as_ref(),
            Mode::Dark => HOUSE_PAYLOAD.dark.as_ref(),
        }
        .map_or_else(String::new, |house| house.window_fill.clone());
        self.fills.plan(labels, target.as_deref(), &house)
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
