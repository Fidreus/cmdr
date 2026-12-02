//! `PreviewCounts` over rows that warn: a portability warning is no problem.

use cmdr_fs::validation::{NameRules, PortabilityWarning};

use super::PreviewCounts;
use crate::plan::{PreviewRow, RowStatus};

fn row(warning: Option<PortabilityWarning>) -> PreviewRow {
    PreviewRow {
        row: 0,
        old_name: "a.txt".to_string(),
        new_name: "b.txt".to_string(),
        status: RowStatus::Ready,
        icon_id: None,
        is_directory: false,
        edited: false,
        warning,
    }
}

/// A warned row still counts as ready, and the counts say how many warn, and
/// whether Linux misreads them too, across every row (not only the first page).
#[test]
fn a_warned_row_is_ready_and_counted() {
    let rows = [
        row(Some(PortabilityWarning::WindowsCharacter {
            character: ":".to_string(),
        })),
        row(Some(PortabilityWarning::ReservedName {
            name: "CON".to_string(),
        })),
        row(None),
    ];
    let counts = PreviewCounts::of(&rows, NameRules::windows_format());
    assert_eq!(
        (counts.ready, counts.not_portable, counts.not_portable_on_linux),
        (3, 2, 1)
    );
    let on_a_share = PreviewCounts::of(&rows, NameRules::smb_share());
    assert_eq!(on_a_share.not_portable_on_linux, 0);
}

fn renamed(old_name: &str, new_name: &str, status: RowStatus, is_directory: bool) -> PreviewRow {
    PreviewRow {
        old_name: old_name.to_string(),
        new_name: new_name.to_string(),
        status,
        is_directory,
        ..row(None)
    }
}

/// Only ready files that had an extension count, by `split_name`'s rule: a
/// dotfile and a folder have none, a changed extension is still one.
#[test]
fn ready_files_that_lose_their_extension_are_counted() {
    let rows = [
        renamed("a.txt", "a", RowStatus::Ready, false),
        renamed("b.txt", "b.md", RowStatus::Ready, false),
        renamed("c.txt", "c.", RowStatus::Ready, false),
        renamed("README", "readme", RowStatus::Ready, false),
        renamed(".bashrc", "bashrc", RowStatus::Ready, false),
        renamed("dir.d", "dir", RowStatus::Ready, true),
        renamed("e.txt", "e.txt", RowStatus::Unchanged, false),
        renamed("f.txt", "f", RowStatus::Missing, false),
    ];
    let counts = PreviewCounts::of(&rows, NameRules::POSIX);
    assert_eq!((counts.with_extension, counts.losing_extension), (3, 2));
}
