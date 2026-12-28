//! The header popup's folder-sort row: what it says, and what a pick of it asks for.

use super::click::{ContextClick, context_click};
use super::context_test::render;
use super::popups::{FolderSortPick, PaneSide, folder_sort_pick, header_sort_menu};
use super::{ContextLabel, ContextRow};
use crate::ids::menu_id_to_command;
use cmdr_sort::{SortColumn, SortOrder};

/// The row between the dates and the columns names the column that was clicked, or the way back.
#[test]
fn the_header_popup_offers_the_folder_sort_it_was_given() {
    let pin = FolderSortPick::Pin {
        column: SortColumn::Size,
        order: SortOrder::Descending,
    };
    let pinning = render(&header_sort_menu(PaneSide::Right, None, Some(pin), None));
    assert!(
        pinning.ends_with("separator\nitem folder_sort_right_size_desc menu.sort.alwaysSizeDescending\n"),
        "{pinning}"
    );
    let unpinning = render(&header_sort_menu(
        PaneSide::Left,
        None,
        Some(FolderSortPick::Unpin),
        None,
    ));
    assert!(
        unpinning.ends_with("separator\nitem folder_sort_left_unpin menu.sort.unpinFolder\n"),
        "{unpinning}"
    );
    // A pane that shows no folder (search results) isn't offered one.
    assert!(!render(&header_sort_menu(PaneSide::Left, None, None, None)).contains("folder_sort"));
}

/// Every pick comes back as the pane and the sort its label said, and never as a bar command, which
/// would pin the focused pane's folder instead.
#[test]
fn every_folder_sort_row_picks_its_pane_and_sort() {
    let columns = [
        SortColumn::Name,
        SortColumn::Extension,
        SortColumn::Size,
        SortColumn::Modified,
        SortColumn::Created,
        SortColumn::Added,
        SortColumn::Tags,
        SortColumn::Attributes,
    ];
    let pins = columns.into_iter().flat_map(|column| {
        [SortOrder::Ascending, SortOrder::Descending].map(|order| FolderSortPick::Pin { column, order })
    });
    let mut labels = std::collections::HashSet::new();
    for pick in pins.chain([FolderSortPick::Unpin]) {
        for pane in [PaneSide::Left, PaneSide::Right] {
            let rows = header_sort_menu(pane, None, Some(pick), None);
            let Some(ContextRow::Item(item)) = rows.last() else {
                panic!("{pick:?} has no row");
            };
            assert_eq!(folder_sort_pick(&item.id), Some((pane, pick)));
            assert_eq!(context_click(&item.id), Some(ContextClick::FolderSort { pane, pick }));
            assert_eq!(menu_id_to_command(&item.id), None, "{}", item.id);
            let ContextLabel::Key(label) = &item.label else {
                panic!("{pick:?} has no catalog label");
            };
            labels.insert(label.key);
        }
    }
    assert_eq!(labels.len(), 17, "every pick has words of its own");
    assert_eq!(folder_sort_pick("sort_pin_folder"), None);
}

/// The pick crosses IPC as a tagged union, both ways: the frontend asks for a row with it and gets it back.
#[test]
fn a_folder_sort_pick_crosses_the_wire_tagged() {
    let pin = FolderSortPick::Pin {
        column: SortColumn::Added,
        order: SortOrder::Ascending,
    };
    let json = r#"{"kind":"pin","column":"added","order":"ascending"}"#;
    assert_eq!(serde_json::to_string(&pin).unwrap(), json);
    assert_eq!(serde_json::from_str::<FolderSortPick>(json).unwrap(), pin);
    assert_eq!(
        serde_json::to_string(&FolderSortPick::Unpin).unwrap(),
        r#"{"kind":"unpin"}"#
    );
}
