use super::*;
use crate::test_support::TestDir;
use crate::themes::folder::FOLDER_NAME;

const BLUE_FILL: &str = "#0000aaff";

fn host(dir: &TestDir) -> ThemeHost {
    ThemeHost::new(dir.to_path_buf(), PolicyPins::default())
}

fn write_theme(dir: &TestDir, name: &str, source: &str) {
    let folder = dir.join(FOLDER_NAME);
    std::fs::create_dir_all(&folder).expect("create the themes folder");
    std::fs::write(folder.join(name), source).expect("write the theme");
}

fn input(theme: &ActiveTheme, mode: Mode, key: &str) -> Option<String> {
    let payload = theme.payload.as_ref()?;
    let mode = match mode {
        Mode::Light => payload.light.as_ref(),
        Mode::Dark => payload.dark.as_ref(),
    }?;
    mode.inputs.get(key).cloned()
}

fn kinds(theme: &ActiveTheme) -> Vec<ThemeProblemKind> {
    theme.problems.iter().map(|problem| problem.kind.clone()).collect()
}

const SUPPORTED: ThemeSupport = ThemeSupport {
    color_mix: true,
    forced_colors: false,
};

fn open(labels: &[&str]) -> BTreeSet<String> {
    labels.iter().map(|label| (*label).to_owned()).collect()
}

#[test]
fn the_house_look_and_built_ins_paint_without_a_file() {
    let dir = TestDir::new("themes-host-built-in");
    let mut host = host(&dir);
    assert_eq!(host.select("cmdr").payload, None);
    let retro = host.select("retro-blue").clone();
    assert_eq!(input(&retro, Mode::Dark, "background").as_deref(), Some(BLUE_FILL));
    assert!(retro.problems.is_empty());
    assert!(host.painted().is_some());
}

#[test]
fn an_unknown_built_in_says_so_and_paints_the_house_look() {
    let dir = TestDir::new("themes-host-unknown");
    let mut host = host(&dir);
    let theme = host.select("neon-pink").clone();
    assert_eq!(theme.payload, None);
    assert_eq!(
        kinds(&theme),
        [ThemeProblemKind::UnknownBuiltIn { id: "neon-pink".into() }]
    );
}

#[test]
fn a_file_theme_applies_and_becomes_the_persisted_last_good() {
    let dir = TestDir::new("themes-host-file");
    write_theme(&dir, "blue.toml", "text = \"#111111\"\n");
    let mut host = host(&dir);
    let theme = host.select("file:blue.toml").clone();
    assert_eq!(input(&theme, Mode::Light, "text").as_deref(), Some("#111111ff"));
    assert!(theme.problems.is_empty());
    let stored = last_good::load(dir.as_ref()).expect("persisted");
    assert!(stored.belongs_to("file:blue.toml"));
}

#[test]
fn a_broken_save_keeps_the_last_good_value_of_each_failed_key() {
    let dir = TestDir::new("themes-host-broken");
    write_theme(&dir, "blue.toml", "text = \"#111111\"\nsurface = \"#222222\"\n");
    let mut host = host(&dir);
    host.select("file:blue.toml");
    write_theme(&dir, "blue.toml", "text = \"#zzz\"\nsurface = \"#333333\"\n");
    let theme = host.select("file:blue.toml").clone();
    assert_eq!(input(&theme, Mode::Light, "text").as_deref(), Some("#111111ff"));
    assert_eq!(input(&theme, Mode::Light, "surface").as_deref(), Some("#333333ff"));
    let payload = theme.payload.expect("a payload");
    assert_eq!(payload.problems.len(), 1, "the parse problem rides along");
    // The merge is the new last good, so a relaunch paints the same.
    let stored = last_good::load(dir.as_ref()).expect("persisted");
    let stored = ThemePayload::from(&stored.theme);
    assert_eq!(stored.light, payload.light);
}

#[test]
fn an_unreadable_file_keeps_the_whole_last_good_theme() {
    let dir = TestDir::new("themes-host-unreadable");
    write_theme(&dir, "blue.toml", "text = \"#111111\"\n");
    let mut host = host(&dir);
    host.select("file:blue.toml");
    write_theme(&dir, "blue.toml", "");
    let theme = host.select("file:blue.toml").clone();
    assert_eq!(kinds(&theme), [ThemeProblemKind::EmptyFile]);
    assert_eq!(input(&theme, Mode::Light, "text").as_deref(), Some("#111111ff"));
    // A file that didn't read has no parse to report.
    assert!(theme.payload.as_ref().is_some_and(|p| p.statuses.is_empty()));
}

#[test]
fn a_broken_first_read_with_no_last_good_derives_failed_keys() {
    let dir = TestDir::new("themes-host-first-broken");
    write_theme(&dir, "blue.toml", "background = \"#ff000080\"\ntext = \"#123456\"\n");
    let theme = host(&dir).select("file:blue.toml").clone();
    assert_eq!(input(&theme, Mode::Light, "background").as_deref(), Some("#ffffffff"));
    assert_eq!(input(&theme, Mode::Light, "text").as_deref(), Some("#123456ff"));
}

#[test]
fn a_file_missing_at_startup_paints_its_persisted_last_good_or_the_house_look() {
    let dir = TestDir::new("themes-host-startup-missing");
    // No last good: the house look, and a status-line problem.
    let theme = host(&dir).select("file:blue.toml").clone();
    assert_eq!(theme.payload, None);
    assert_eq!(kinds(&theme), [ThemeProblemKind::FolderMissing]);

    write_theme(&dir, "blue.toml", "text = \"#111111\"\n");
    host(&dir).select("file:blue.toml");
    std::fs::remove_file(dir.join(FOLDER_NAME).join("blue.toml")).expect("remove");
    // A relaunch: a fresh host finds the persisted last good.
    let theme = host(&dir).select("file:blue.toml").clone();
    assert_eq!(kinds(&theme), [ThemeProblemKind::MissingAtStartup]);
    assert_eq!(input(&theme, Mode::Light, "text").as_deref(), Some("#111111ff"));
}

#[test]
fn a_file_that_goes_away_mid_session_is_file_missing() {
    let dir = TestDir::new("themes-host-gone");
    write_theme(&dir, "blue.toml", "text = \"#111111\"\n");
    let mut host = host(&dir);
    host.select("file:blue.toml");
    std::fs::remove_file(dir.join(FOLDER_NAME).join("blue.toml")).expect("remove");
    let theme = host.select("file:blue.toml").clone();
    assert_eq!(kinds(&theme), [ThemeProblemKind::FileMissing]);
    assert_eq!(input(&theme, Mode::Light, "text").as_deref(), Some("#111111ff"));
}

#[test]
fn the_last_good_belongs_to_the_current_selection_only() {
    let dir = TestDir::new("themes-host-selection");
    write_theme(&dir, "blue.toml", "text = \"#111111\"\n");
    let mut host = host(&dir);
    host.select("file:blue.toml");
    // Another file, missing: blue's last good doesn't paint it.
    let theme = host.select("file:red.toml").clone();
    assert_eq!(theme.payload, None);
    // A built-in or the house look clears the persisted copy.
    host.select("file:blue.toml");
    host.select("retro-blue");
    assert_eq!(last_good::load(dir.as_ref()), None);
    host.select("file:blue.toml");
    host.select("cmdr");
    assert_eq!(last_good::load(dir.as_ref()), None);
}

#[test]
fn a_bad_file_name_is_not_a_file() {
    let dir = TestDir::new("themes-host-bad-name");
    let theme = host(&dir).select("file:../settings.json").clone();
    assert_eq!(kinds(&theme), [ThemeProblemKind::NotAFile]);
    assert_eq!(theme.payload, None);
}

#[test]
fn a_policy_pin_marks_the_theme_accent_and_appearance_overridden() {
    let dir = TestDir::new("themes-host-policy");
    let mut host = host(&dir);
    // Retro blue sets an accent and forces dark.
    host.select("retro-blue");
    assert!(!host.active().accent_overridden && !host.active().appearance_overridden);
    host.set_pins(PolicyPins {
        app_color: true,
        mode: true,
    });
    assert!(host.active().accent_overridden && host.active().appearance_overridden);
    // Each pin marks only its own setting.
    host.set_pins(PolicyPins {
        app_color: false,
        mode: true,
    });
    assert!(!host.active().accent_overridden && host.active().appearance_overridden);
    host.set_pins(PolicyPins {
        app_color: true,
        mode: true,
    });
    // A theme that sets neither isn't overridden by the same pins.
    write_theme(&dir, "plain.toml", "text = \"#111111\"\n");
    host.select("file:plain.toml");
    assert!(!host.active().accent_overridden && !host.active().appearance_overridden);
    host.select("cmdr");
    assert!(!host.active().accent_overridden);
}

#[test]
fn unknown_support_paints_no_fill() {
    let dir = TestDir::new("themes-host-support-unknown");
    let mut host = host(&dir);
    host.select("retro-blue");
    assert_eq!(host.theme_fill(Mode::Dark), None);
    assert!(host.plan_fills(&open(&["main"]), Mode::Dark).is_empty());
    assert!(host.set_support(SUPPORTED));
    assert!(!host.set_support(SUPPORTED));
    assert_eq!(
        host.plan_fills(&open(&["main"]), Mode::Dark),
        [("main".to_owned(), BLUE_FILL.to_owned())]
    );
}

#[test]
fn forced_colors_or_no_color_mix_suspend_fills_back_to_the_house() {
    let dir = TestDir::new("themes-host-forced");
    let mut host = host(&dir);
    host.select("retro-blue");
    host.set_support(SUPPORTED);
    host.plan_fills(&open(&["main"]), Mode::Dark);
    host.set_support(ThemeSupport {
        color_mix: true,
        forced_colors: true,
    });
    assert_eq!(
        host.plan_fills(&open(&["main"]), Mode::Dark),
        [("main".to_owned(), "#1e1e1eff".to_owned())]
    );
    host.set_support(ThemeSupport {
        color_mix: false,
        forced_colors: false,
    });
    assert_eq!(host.theme_fill(Mode::Dark), None);
}

#[test]
fn a_one_mode_theme_has_no_fill_in_its_missing_mode() {
    let dir = TestDir::new("themes-host-one-mode");
    write_theme(&dir, "light.toml", "[light]\nbackground = \"#fafafa\"\n");
    let mut host = host(&dir);
    host.set_support(SUPPORTED);
    host.select("file:light.toml");
    assert_eq!(host.theme_fill(Mode::Light).as_deref(), Some("#fafafaff"));
    assert_eq!(host.theme_fill(Mode::Dark), None);
}

#[test]
fn a_forced_appearance_picks_the_fill_mode_and_system_follows_the_app() {
    let dir = TestDir::new("themes-host-mode");
    let mut host = host(&dir);
    host.select("retro-blue");
    assert_eq!(host.mode(false), Mode::Dark);
    host.select("cmdr");
    assert_eq!(host.mode(false), Mode::Light);
    assert_eq!(host.mode(true), Mode::Dark);
}

#[test]
fn a_glass_window_never_gets_a_fill_and_the_opener_hands_over_to_rust() {
    let dir = TestDir::new("themes-host-hand-off");
    let mut host = host(&dir);
    host.set_support(SUPPORTED);
    host.select("retro-blue");
    // The opener painted the theme at creation: nothing more to do for the same theme.
    host.report_window("viewer-1", true, Some(BLUE_FILL));
    host.report_window("settings", false, None);
    let windows = open(&["viewer-1", "settings"]);
    assert!(host.plan_fills(&windows, Mode::Dark).is_empty());
    // A later apply is Rust's: back to the house look repaints the viewer only.
    host.select("cmdr");
    assert_eq!(
        host.plan_fills(&windows, Mode::Dark),
        [("viewer-1".to_owned(), "#1e1e1eff".to_owned())]
    );
}

#[test]
fn the_host_records_the_fill_the_opener_painted_not_its_own() {
    let dir = TestDir::new("themes-host-stale-opener");
    let mut host = host(&dir);
    host.set_support(SUPPORTED);
    host.select("retro-blue");
    // The opener read its fill before the theme reached it: it painted the house look, and a
    // second one an older theme's fill. Rust repaints both with the theme it has now.
    host.report_window("viewer-1", true, None);
    host.report_window("viewer-2", true, Some("#123456ff"));
    assert_eq!(
        host.plan_fills(&open(&["viewer-1", "viewer-2"]), Mode::Dark),
        [
            ("viewer-1".to_owned(), BLUE_FILL.to_owned()),
            ("viewer-2".to_owned(), BLUE_FILL.to_owned())
        ]
    );
    // A malformed report counts as no theme fill.
    host.report_window("viewer-3", true, Some("blue"));
    assert_eq!(
        host.plan_fills(&open(&["viewer-3"]), Mode::Dark),
        [("viewer-3".to_owned(), BLUE_FILL.to_owned())]
    );
}

#[test]
fn a_policy_pin_on_the_mode_makes_the_fills_follow_the_app() {
    let dir = TestDir::new("themes-host-mode-pinned");
    let mut host = host(&dir);
    // Retro blue forces dark; the pinned mode wins, like `theme.ts::effectiveAppearance`.
    host.select("retro-blue");
    host.set_pins(PolicyPins {
        app_color: false,
        mode: true,
    });
    assert_eq!(host.mode(false), Mode::Light);
    assert_eq!(host.mode(true), Mode::Dark);
    host.set_pins(PolicyPins::default());
    assert_eq!(host.mode(false), Mode::Dark);
}
