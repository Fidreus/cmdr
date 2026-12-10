// Native-menu event listeners. Typed `on*` wrappers over the `tauri-specta`
// `events.viewModeChanged` / `events.menuSort` helpers. These are emitted
// directly from menu clicks (not via `execute-command`) so the FE applies the
// state change without double-toggling. `settings-changed` (the "Show hidden
// files" CheckMenuItem) is wrapped in `settings.ts` as `onSettingsChanged`,
// alongside the rest of the settings IPC.

import { events } from '#lib/ipc/bindings.js'
import { listenEvent, listenVoidEvent } from './ipc-types'

/**
 * The native menu bar was thrown away and rebuilt in a new language, so every
 * item is a NEW object and anything the frontend had pushed onto the old ones is
 * gone: custom accelerators, the pin/unpin label, the "Reopen closed tab"
 * enabled flag, the "Select all of the same kind" label, and the enable/disable
 * context. The listener's job is to push all of it back. Checked states and the
 * per-pane view modes survive the rebuild (Rust restores those itself).
 */
export const onMenuBarRebuilt = listenEvent(() => events.menuBarRebuilt)

/**
 * A per-pane view-mode CheckMenuItem (Full / Brief) flipped from the native
 * menu. The payload carries the target `pane` and the new `mode` so the FE
 * updates that pane without changing focus.
 */
export const onViewModeChanged = listenEvent(() => events.viewModeChanged)

/**
 * A Sort-by menu item clicked. The payload's `action` is `'sortBy'` (then
 * `value` is a column name) or `'sortOrder'` (then `value` is `'asc'` /
 * `'desc'`).
 */
export const onMenuSort = listenEvent(() => events.menuSort)

/** A search-result context menu asks the focused pane to reveal its primary clicked row. */
export const onShowSearchResultInFolder = listenEvent(() => events.showSearchResultInFolder)

/**
 * A folder's "Don't index images in this folder" / "Index images here again"
 * context-menu item clicked. The payload carries the right-clicked folder's
 * absolute path and the target `excluded` state; the FE persists
 * `mediaIndex.excludedFolders` and live-applies it via
 * `media_index_set_excluded_folder`.
 */
export const onMediaIndexFolderExclusion = listenEvent(() => events.mediaIndexFolderExclusion)

/**
 * A folder's "Add to indexed folders" / "Remove from indexed folders" context-menu
 * item clicked. The payload carries the right-clicked folder's absolute path and the
 * target `chosen` state; the FE persists `mediaIndex.alwaysIndexFolders` and
 * live-applies it via `media_index_set_always_index_folder` (adding kicks a pass).
 */
export const onMediaIndexFolderChoice = listenEvent(() => events.mediaIndexFolderChoice)

/**
 * An "Open with" click on a file inside an archive (or a repo's `.git` snapshot)
 * couldn't copy the file out, so no app launched. The payload names the file, the
 * app, and the typed reason the toast words.
 */
export const onOpenWithCopyRefused = listenEvent(() => events.openWithCopyRefused)

/**
 * An "Open with" click on a file whose volume hands out paths no other app can open
 * right now (a direct SMB share whose macOS mount is gone, a phone, a server), so no
 * app launched. The payload names the app.
 */
export const onOpenWithNotOnThisMac = listenEvent(() => events.openWithNotOnThisMac)

/**
 * Windows: an "Open with" click on a file whose path has no plain spelling another app reads
 * as this same file (too long, a name ending in a dot or space, a device name like `CON`), so
 * no app launched. The payload names the file.
 */
export const onOpenWithNoPlainPath = listenEvent(() => events.openWithNoPlainPath)

/**
 * "Open with > Other…"'s app picker never appeared: macOS refused its panel, which happens
 * after a silent update replaced the app bundle (`src-tauri/src/native_picker.rs`).
 */
export const onNativePickerRefused = listenVoidEvent(() => events.nativePickerRefused)

/**
 * An "Open with" click on a file inside an archive (or a repo's `.git` snapshot) did
 * launch the app, on a read-only copy. The payload names the first copy, how many rows
 * were copies, and the app, for the toast that says changes stay in the copy.
 */
export const onOpenWithCopyLaunched = listenEvent(() => events.openWithCopyLaunched)
