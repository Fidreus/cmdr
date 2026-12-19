//! Background mode's decisions that don't need a running app.

use super::*;

#[test]
fn background_mode_is_off_unless_the_file_says_true() {
    assert_eq!(parse_settings("{}"), BackgroundSettings::default());
    assert_eq!(parse_settings("not json"), BackgroundSettings::default());
    assert_eq!(
        parse_settings(r#"{"behavior.keepRunningInBackground": "true"}"#),
        BackgroundSettings::default(),
        "a hand-edited string isn't a yes"
    );
}

#[test]
fn both_settings_read_from_their_flat_keys() {
    assert_eq!(
        parse_settings(r#"{"behavior.keepRunningInBackground": true, "behavior.backgroundCloseSheetShown": true}"#),
        BackgroundSettings {
            enabled: true,
            close_sheet_shown: true,
        }
    );
}

/// The last window going away is the one exit with no code, and the only one background mode
/// refuses. Exercised on the statics, so one test owns them start to finish.
#[test]
fn only_the_last_window_going_away_is_refused_and_only_while_windowless() {
    WINDOWLESS.store(false, Ordering::Release);
    assert!(!keeps_process(None), "with a window, a codeless exit is the old quit");

    WINDOWLESS.store(true, Ordering::Release);
    assert!(
        keeps_process(None),
        "with no window, the last window going is not a quit"
    );
    assert!(!keeps_process(Some(0)), "⌘Q and the menu bar item's Quit carry a code");
    assert!(!keeps_process(Some(tauri::RESTART_EXIT_CODE)));

    WINDOWLESS.store(false, Ordering::Release);
}
