use super::*;
use crate::archive_format::{Compression, TarCodec};

fn table(added: &[&str], removed: &[&str]) -> ArchiveExtensions {
    ArchiveExtensions::from_overrides(&ArchiveExtensionOverrides {
        added: added.iter().map(|x| (*x).to_owned()).collect(),
        removed: removed.iter().map(|x| (*x).to_owned()).collect(),
    })
}

#[test]
fn the_built_in_table_answers_as_the_suffix_table_always_did() {
    let built_in = ArchiveExtensions::BUILT_IN;
    assert!(built_in.is_built_in());
    assert_eq!(built_in.verdict("a.zip"), Some(NameVerdict::Known(ArchiveFormat::Zip)));
    assert_eq!(
        built_in.format_for_name("a.TAR.GZ"),
        Some(ArchiveFormat::Tar(TarCodec::Gzip))
    );
    assert_eq!(built_in.verdict("a.ktmod"), None);
    assert_eq!(built_in.verdict("setup.exe"), None, "the sniffed tier stays apart");
    assert_eq!(built_in, ArchiveExtensions::default());
}

#[test]
fn an_added_extension_is_an_archive_with_no_format_by_name() {
    let table = table(&["ktmod"], &[]);
    assert_eq!(table.verdict("mod.ktmod"), Some(NameVerdict::Added));
    assert_eq!(table.verdict("MOD.KTMOD"), Some(NameVerdict::Added), "case-insensitive");
    assert!(table.names_archive("mod.ktmod"));
    assert_eq!(
        table.format_for_name("mod.ktmod"),
        None,
        "only its bytes say which format"
    );
    assert_eq!(table.verdict(".ktmod"), None, "a dotfile has no stem");
    assert_eq!(table.verdict("mod.ktmod.txt"), None);
}

#[test]
fn a_removed_built_in_is_a_plain_file_and_the_rest_stay() {
    let table = table(&[], &["cbr"]);
    assert_eq!(table.verdict("issue.cbr"), None);
    assert!(!table.names_archive("issue.cbr"));
    assert_eq!(table.format_for_name("issue.cbr"), None);
    assert_eq!(table.verdict("a.rar"), Some(NameVerdict::Known(ArchiveFormat::Rar)));
}

#[test]
fn the_longest_suffix_decides_and_a_removed_longest_one_makes_a_plain_file() {
    // Removing `.tar.gz` doesn't turn `x.tar.gz` into a single `.gz`.
    let without_tar_gz = table(&[], &["tar.gz"]);
    assert_eq!(without_tar_gz.verdict("x.tar.gz"), None);
    assert_eq!(
        without_tar_gz.verdict("x.gz"),
        Some(NameVerdict::Known(ArchiveFormat::Compressed(Compression::Gzip)))
    );
    // Removing `.gz` leaves `.tar.gz` a tar.
    let without_gz = table(&[], &["gz"]);
    assert_eq!(
        without_gz.verdict("x.tar.gz"),
        Some(NameVerdict::Known(ArchiveFormat::Tar(TarCodec::Gzip)))
    );
    assert_eq!(without_gz.verdict("x.gz"), None);
    // An added suffix longer than a built-in one it ends in wins, a shorter one loses.
    let added = table(&["backup.zip", "z"], &[]);
    assert_eq!(added.verdict("a.backup.zip"), Some(NameVerdict::Added));
    assert_eq!(added.verdict("a.zip"), Some(NameVerdict::Known(ArchiveFormat::Zip)));
}

#[test]
fn entries_are_normalized_and_what_cant_be_a_suffix_is_dropped() {
    let table = table(
        &[
            " .KtMod ", "ktmod", "", ".", "a/b", "a b", "t\tb", "exe", "foo.exe", "zip", "x..y", "war",
        ],
        &["  .CBR", "notbuiltin", "zip"],
    );
    assert_eq!(table.added(), ["ktmod", "war"].map(|x| format!(".{x}")));
    assert!(table.removes(".cbr"));
    assert!(!table.removes(".zip"), "added and removed at once stays an archive");
    assert_eq!(table.verdict("setup.exe"), None, "an .exe stays the sniffed tier's");
    assert_eq!(table.verdict("a.zip"), Some(NameVerdict::Known(ArchiveFormat::Zip)));
}

#[test]
fn an_added_suffix_in_another_script_matches_case_insensitively() {
    let table = table(&["КТМОД"], &[]);
    assert_eq!(table.verdict("мод.Ктмод"), Some(NameVerdict::Added));
}

#[test]
fn a_later_rar_part_stays_a_plain_file_whatever_the_table_says() {
    let table = table(&["part2.rar"], &[]);
    assert_eq!(table.verdict("x.part2.rar"), None);
}

#[test]
fn equal_overrides_compile_to_equal_tables_whatever_their_order() {
    assert_eq!(
        table(&["war", "ktmod"], &["cbr", "cb7"]),
        table(&["ktmod", "war", "war"], &["cb7", "cbr"])
    );
}

#[test]
fn a_built_in_extension_is_known_in_any_spelling_and_an_added_one_is_not() {
    assert!(is_built_in_archive_extension("cbr"));
    assert!(is_built_in_archive_extension(".TAR.GZ"));
    assert!(is_built_in_archive_extension("tar.Z"));
    assert!(!is_built_in_archive_extension("ktmod"));
    assert!(!is_built_in_archive_extension("foo.zip"), "a row is matched whole");
    assert!(!is_built_in_archive_extension(""));
}
