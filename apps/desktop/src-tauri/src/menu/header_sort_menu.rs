//! The file list header popup's pick events. The popup itself (Date modified, Date created, and
//! Date added, the date the pane ASKED for checked, then in Full view the column checks and
//! "Automatic column widths") is `cmdr_menu::context::popups`'s `header_sort_menu`, opened by a
//! right-click on either view's header and by the Full date header's chevron.
//!
//! A pick comes back carrying the PANE: a right-click on the unfocused pane's header acts on that
//! pane, which `menu-sort` and the bar's commands (the focused pane's lanes) can't say. A date comes
//! back as [`DateSortMenuPick`], applied by `pane/sorting/sort-operations.ts` (`pickSortColumn`),
//! so picking the checked date does nothing there; a column row as [`FullColumnsPick`].

use cmdr_listing::SortColumn;
pub use cmdr_menu::context::popups::{HeaderColumnPick, HeaderColumns, PaneSide};
use serde::{Deserialize, Serialize};
use tauri_specta::Event;

/// `date-sort-menu-pick`: a date was picked from a file list header's Sort by popup. Emitted to
/// the main window, which sorts `pane` by `column` unless that pane already asked for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct DateSortMenuPick {
    pub pane: PaneSide,
    pub column: SortColumn,
}

/// `full-columns-pick`: one of the header popup's column rows was picked (a column's check or
/// "Automatic column widths"). Emitted to the main window, which changes that pane's active tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct FullColumnsPick {
    pub pane: PaneSide,
    pub pick: HeaderColumnPick,
}
