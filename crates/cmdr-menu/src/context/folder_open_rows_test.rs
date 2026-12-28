//! The rows that open a folder somewhere else: "Open in new tab" and "Open in other pane".

use super::*;

/// A folder row opens in a new tab of its pane (#160), first, where a file's Open sits; a file row
/// never offers it, and the pick runs the palette's command on the cursor row.
#[test]
fn a_folder_row_opens_in_a_new_tab() {
    let folder = render(&file_menu(&facts("Photos", true, EVERY_PANE_FACT), Platform::Linux));
    assert!(
        folder.contains(
            "separator\nitem ctx:open_in_new_tab menu.context.openInNewTab [own]\nitem ctx:open_in_other_pane_from_left"
        ),
        "{folder}"
    );
    let file = render(&file_menu(&facts("a.txt", false, EVERY_PANE_FACT), Platform::Linux));
    assert!(!file.contains("open_in_new_tab"), "{file}");
    assert_eq!(
        menu_id_to_command("open_in_new_tab"),
        Some(("nav.openInNewTab", crate::ids::CommandScope::FileScoped))
    );
}

/// "Open in other pane" sits under "Open in new tab" on a folder row, one menu id per direction, so
/// its pick runs the matching "copy path" command and the row shows that command's ⌘→ or ⌘←.
#[test]
fn a_folder_row_opens_in_the_other_pane() {
    for (side, id, command_id) in [
        (
            PaneSide::Left,
            "open_in_other_pane_from_left",
            "pane.copyPathLeftToRight",
        ),
        (
            PaneSide::Right,
            "open_in_other_pane_from_right",
            "pane.copyPathRightToLeft",
        ),
    ] {
        let pane = PaneFacts {
            folder_opens_from: Some(side),
            ..EVERY_PANE_FACT
        };
        for platform in Platform::ALL {
            let folder = render(&file_menu(&facts("Photos", true, pane), platform));
            assert!(
                folder.contains(&format!(
                    "item ctx:open_in_new_tab menu.context.openInNewTab [own]\n\
                     item ctx:{id} menu.context.openInOtherPane [own]\n"
                )),
                "{folder}"
            );
            assert_eq!(folder.matches("open_in_other_pane").count(), 1, "{folder}");
            let file = render(&file_menu(&facts("a.txt", false, pane), platform));
            assert!(!file.contains("open_in_other_pane"), "{file}");
            let archive = FileMenuFacts {
                is_archive: true,
                ..facts("comic.cbz", false, pane)
            };
            assert!(!render(&file_menu(&archive, platform)).contains("open_in_other_pane"));
        }
        assert_eq!(
            menu_id_to_command(id),
            Some((command_id, crate::ids::CommandScope::FileScoped))
        );
        assert_eq!(
            context_click(&format!("ctx:{id}")),
            Some(ContextClick::RowCommand {
                command_id,
                scope: crate::ids::CommandScope::FileScoped
            })
        );
    }
}

/// A surface with no pane (the Search dialog) or no tabs to open into (the Servers list) offers
/// neither row.
#[test]
fn a_folder_row_with_no_pane_offers_neither_open_row() {
    let pane = PaneFacts {
        folder_opens_from: None,
        ..EVERY_PANE_FACT
    };
    let folder = render(&file_menu(&facts("Photos", true, pane), Platform::MacOs));
    assert!(
        !folder.contains("open_in_new_tab") && !folder.contains("open_in_other_pane"),
        "{folder}"
    );
}
