use cmdr_fs::validation::{LengthLimit, NameFormat, NameTier};
use proptest::prelude::*;

use super::*;

const WINDOWS: NameRules = NameRules {
    format: NameFormat::Windows,
    windows_characters: NameTier::Refuse,
    reserved_names: NameTier::Refuse,
    name_limit: LengthLimit::UTF16_255,
    path_limit: None,
};
const MAC: NameRules = NameRules::posix(LengthLimit::UTF16_255);
const LINUX: NameRules = NameRules::POSIX;

fn named(server: &str, rules: NameRules) -> String {
    LocalName::under(server, rules).into()
}

#[test]
fn a_name_the_disk_takes_stays_as_it_is() {
    for name in ["site.conf", ".env", "Makefile", "árvíz.tar.gz", "a b.txt"] {
        for rules in [WINDOWS, MAC, LINUX] {
            assert_eq!(named(name, rules), name);
        }
    }
    assert_eq!(
        named("what?.txt", MAC),
        "what?.txt",
        "only Windows minds a question mark"
    );
}

#[test]
fn a_name_the_disk_cant_hold_changes_and_keeps_its_extension() {
    assert_eq!(named("10:30.log", MAC), "10_30.log");
    assert_eq!(named("a/b.log", LINUX), "a_b.log");
    assert_eq!(named("a<b>|c?.json", WINDOWS), "a_b__c_.json");
    assert_eq!(named("con.txt", WINDOWS), "_con.txt");
    assert_eq!(named("notes.txt. ", WINDOWS), "notes.txt");
    assert_eq!(named("...", WINDOWS), "file");
    assert_eq!(named("..", LINUX), "file");
    assert_eq!(named("", LINUX), "file");
}

#[test]
fn a_name_too_long_for_the_disk_loses_the_end_of_its_stem() {
    // 200 letters of two bytes each: fine on a Linux server with bigger limits, too long for ext4.
    let long = format!("{}.conf", "é".repeat(200));
    let local = named(&long, LINUX);
    assert!(local.ends_with("é.conf"), "{local}");
    assert!(local.len() <= 255 - ROOM_FOR_EDITORS);
    assert_eq!(named(&long, MAC), long, "APFS counts UTF-16 units, so it fits there");
}

proptest! {
    /// Whatever a server calls a file, the disk takes the name made of it, and reads it back.
    #[test]
    fn every_server_name_gets_a_name_the_disk_takes(name in "\\PC{0,300}|[a-zA-Z:/. ?*\u{0}\u{1}]{0,12}") {
        for rules in [WINDOWS, MAC, LINUX] {
            let local = named(&name, rules);
            prop_assert!(takes(&local, rules), "{local:?}");
            prop_assert!(!local.contains(['/', ':', '\0']));
        }
        let stored: String = LocalName::of(&name).into();
        prop_assert!(LocalName::try_from(stored).is_ok());
    }
}
