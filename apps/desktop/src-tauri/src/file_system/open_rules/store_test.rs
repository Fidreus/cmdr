//! The rules file: rules survive a restart, a no-op or refused edit writes nothing, a damaged
//! or other-version file is set aside (and the person told), and a hand-edited file is tidied.

use super::rules::{save_rule, set_for_extension};
use super::store::{FILENAME, RuleStore};
use super::{OpenRule, OpenRuleRefusal, RuleApp};
use crate::state_recovery::StateFile;
use crate::state_recovery::testing;
use crate::test_support::TestDir;

fn app(id: &str) -> RuleApp {
    RuleApp {
        bundle_id: Some(format!("com.example.{id}")),
        path: format!("/Applications/{id}.app").into(),
        display_name: id.to_string(),
    }
}

fn rule(extensions: &[&str], id: &str) -> OpenRule {
    OpenRule {
        extensions: extensions.iter().map(|e| e.to_string()).collect(),
        app: app(id),
    }
}

fn attached(dir: &TestDir) -> RuleStore {
    let store = RuleStore::new();
    store.attach_at(dir.join(FILENAME));
    store
}

#[test]
fn rules_survive_a_restart_in_their_order() {
    let dir = TestDir::new("open_rules_restart");
    let writer = attached(&dir);
    writer
        .edit("a save", |rules| {
            save_rule(rules, None, rule(&["flac", "mp3"], "player"))
        })
        .expect("saves");
    writer
        .edit("a set", |rules| set_for_extension(rules, ".PDF", Some(app("reader"))))
        .expect("sets");

    let reader = attached(&dir);
    assert_eq!(
        reader.rules(),
        vec![rule(&["flac", "mp3"], "player"), rule(&["pdf"], "reader")]
    );
    assert_eq!(reader.rule_for_extension("pdf"), Some(rule(&["pdf"], "reader")));
    assert_eq!(reader.rule_for_extension("txt"), None);
}

#[test]
fn the_file_carries_a_version() {
    let dir = TestDir::new("open_rules_envelope");
    let store = attached(&dir);
    store
        .edit("a save", |rules| save_rule(rules, None, rule(&["flac"], "player")))
        .expect("saves");
    let json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join(FILENAME)).expect("written")).expect("JSON");
    assert_eq!(json["version"], 1);
    assert_eq!(json["rules"][0]["extensions"][0], "flac");
    assert_eq!(json["rules"][0]["app"]["bundleId"], "com.example.player");
}

#[test]
fn a_refused_or_unchanged_edit_writes_nothing() {
    let dir = TestDir::new("open_rules_no_write");
    let store = attached(&dir);
    let refused = store.edit("a save", |rules| save_rule(rules, None, rule(&[], "player")));
    assert_eq!(refused, Err(OpenRuleRefusal::NoExtensions));
    let unchanged = store
        .edit("a stop", |rules| set_for_extension(rules, "flac", None))
        .expect("nothing to stop is fine");
    assert!(!unchanged.changed);
    assert!(!dir.join(FILENAME).exists(), "nothing was written");
}

#[test]
fn a_damaged_file_is_set_aside_and_the_list_starts_empty() {
    let notices = testing::capture_recoveries();
    let dir = TestDir::new("open_rules_damaged");
    std::fs::write(dir.join(FILENAME), b"{ not json").expect("write");
    let store = attached(&dir);
    assert!(store.rules().is_empty());
    assert_eq!(testing::kept_copies(&dir.join(FILENAME)).len(), 1);
    let recoveries = notices.recoveries();
    assert_eq!(recoveries.len(), 1);
    assert_eq!(recoveries[0].file, StateFile::OpenWithRules);

    store
        .edit("a save", |rules| save_rule(rules, None, rule(&["flac"], "player")))
        .expect("the fresh list saves");
    assert_eq!(attached(&dir).rules(), vec![rule(&["flac"], "player")]);
}

/// A file from a newer Cmdr could mean something this one can't read, so it's kept, not
/// overwritten.
#[test]
fn another_version_is_set_aside() {
    let _notices = testing::capture_recoveries();
    let dir = TestDir::new("open_rules_version");
    std::fs::write(dir.join(FILENAME), br#"{"version": 2, "rules": []}"#).expect("write");
    assert!(attached(&dir).rules().is_empty());
    assert_eq!(testing::kept_copies(&dir.join(FILENAME)).len(), 1);
}

/// A hand-edited file that breaks the invariant reads tidied, not set aside: a single bad value
/// isn't a recovery.
#[test]
fn a_hand_edited_file_is_tidied_on_read() {
    let notices = testing::capture_recoveries();
    let dir = TestDir::new("open_rules_tidy");
    let file = serde_json::json!({
        "version": 1,
        "rules": [
            { "extensions": [".FLAC", "mp3", "bad ext"], "app": app("player") },
            { "extensions": ["mp3"], "app": app("other") },
            { "extensions": ["pdf"], "app": app("reader") },
        ],
    });
    std::fs::write(dir.join(FILENAME), file.to_string()).expect("write");
    assert_eq!(
        attached(&dir).rules(),
        vec![rule(&["flac", "mp3"], "player"), rule(&["pdf"], "reader")]
    );
    assert!(notices.recoveries().is_empty());
}

#[test]
fn a_store_with_no_file_keeps_rules_in_memory() {
    let store = RuleStore::new();
    store
        .edit("a save", |rules| save_rule(rules, None, rule(&["flac"], "player")))
        .expect("saves");
    assert_eq!(store.rules(), vec![rule(&["flac"], "player")]);
}
