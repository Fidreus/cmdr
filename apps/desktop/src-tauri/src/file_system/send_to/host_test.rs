//! What Settings shows per remembered app: found (with where and its icon), not found, or not
//! checked yet when the lookup ran out of time.

use std::path::{Path, PathBuf};

use super::super::open_rules::RuleApp;
use super::host::{not_checked, views_with};
use super::{SendToAppStatus, SendToEntry};

fn entry(name: &str) -> SendToEntry {
    SendToEntry {
        app: RuleApp {
            bundle_id: Some(format!("com.example.{name}")),
            path: PathBuf::from(format!("/Volumes/testdisk/{name}.app")),
            display_name: name.to_string(),
        },
        last_used: 1,
    }
}

#[test]
fn a_found_app_says_where_and_carries_its_icon_and_a_missing_one_reads_not_found() {
    let found_at = |app: &RuleApp| (app.display_name == "editor").then(|| app.path.clone());
    let icon = |path: &Path| Some(format!("icon:{}", path.display()));
    let views = views_with(vec![entry("editor"), entry("gone")], found_at, icon);

    assert_eq!(
        views[0].status,
        SendToAppStatus::Found {
            path: PathBuf::from("/Volumes/testdisk/editor.app")
        }
    );
    assert_eq!(views[0].icon.as_deref(), Some("icon:/Volumes/testdisk/editor.app"));
    assert_eq!(views[1].status, SendToAppStatus::NotFound);
    assert_eq!(views[1].icon, None);
}

/// Past the lookup's time, nothing is claimed about any app: they read "not checked yet", not
/// "isn't installed".
#[test]
fn a_lookup_past_its_time_reads_not_checked_yet() {
    let views = not_checked(&[entry("editor"), entry("player")]);
    assert!(views.iter().all(|view| view.status == SendToAppStatus::NotCheckedYet));
    assert_eq!(views[1].app.display_name, "player");
}
