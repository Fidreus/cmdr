//! Whether the clipboard's text is only the text beside files Cmdr copied or cut.
//!
//! ⌘C on files also puts their paths on the clipboard as text, for a text editor. Asked of what
//! the clipboard holds, ❌ not of what this process wrote last, so it holds after a restart and
//! for another Cmdr's copy.

use std::path::PathBuf;

use cmdr_fs::name_fold::composed;

/// What the clipboard offers the box of "Go to folder": its `text`, unless that only stands beside
/// files on their way to another folder. `carries_remote`: it holds files of a server or a phone.
pub(crate) fn text_to_go_to(text: Option<String>, files: &[PathBuf], carries_remote: bool) -> Option<String> {
    text.filter(|text| !text.trim().is_empty() && !carries_remote && !is_text_beside(files, text))
}

/// Whether `text` is what [`super::platform::write_file_urls`] writes beside `files`: their paths,
/// one per line. Finder puts only the names there, and "Copy path" puts no files. In either
/// Unicode form, since a file URL may come back in the other one.
fn is_text_beside(files: &[PathBuf], text: &str) -> bool {
    let paths: Vec<_> = files.iter().map(|file| file.to_string_lossy()).collect();
    !files.is_empty() && composed(&paths.join("\n")) == composed(&text.replace("\r\n", "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_text_goes_in_the_box_and_the_text_beside_copied_files_does_not() {
        let offered = |text: &str, files: &[PathBuf], remote| text_to_go_to(Some(text.into()), files, remote);
        // allowed-native-text: what the OS hands over for a file on the clipboard
        let file = [PathBuf::from("/a/x.txt")];
        assert_eq!(offered("/a/x.txt", &[], false).as_deref(), Some("/a/x.txt"));
        assert_eq!(offered("/a/x.txt", &file, false), None);
        assert_eq!(
            offered("x.txt", &[], true),
            None,
            "a phone's file has its name beside it"
        );
        assert_eq!(offered(" \n", &[], false), None);
        assert_eq!(text_to_go_to(None, &file, false), None);
    }

    #[test]
    fn only_the_paths_of_the_copied_files_are_the_text_beside_them() {
        // allowed-native-text: what the OS hands over for a file on the clipboard
        let files = |paths: &[&str]| -> Vec<PathBuf> { paths.iter().map(PathBuf::from).collect() };
        let cases: &[(&[&str], &str, bool)] = &[
            (&["/a/x.txt"], "/a/x.txt", true),
            (&["/a/x.txt", "/a/y"], "/a/x.txt\n/a/y", true),
            (&["C:\\a\\x", "C:\\a\\y"], "C:\\a\\x\r\nC:\\a\\y", true),
            (&["/a/cafe\u{301}"], "/a/caf\u{e9}", true),
            // "Copy path", or text from another app.
            (&[], "/a/x.txt", false),
            (&[], "", false),
            // Finder's copy.
            (&["/a/x.txt"], "x.txt", false),
            (&["/a/x.txt"], "/a", false),
        ];
        for (paths, text, expected) in cases {
            assert_eq!(is_text_beside(&files(paths), text), *expected, "{paths:?} and {text:?}");
        }
    }
}
