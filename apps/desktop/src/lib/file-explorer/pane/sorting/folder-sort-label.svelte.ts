/**
 * What the command palette calls `sort.toggleFolderPin` right now: the way in ("Always sort this folder
 * like this"), or the way back while the focused pane's folder has a sort of its own.
 *
 * A label, ❌ never a decision: the command asks the pins (`folder-sort-pins.svelte.ts`) when it runs.
 * `sort-menu-sync.svelte.ts` is the one writer, beside its push to the menu bar's row. Its own module
 * because the command registry imports it, and the registry can't import the explorer's state.
 */

import { tString } from '#lib/intl/messages.svelte.js'

let pinned = $state(false)

/** Says whether the focused pane's folder has a sort of its own. */
export function publishFolderSortPinned(next: boolean): void {
  pinned = next
}

/** Reactive. */
export function folderSortCommandLabel(): string {
  return pinned ? tString('commands.sortToggleFolderPin.unpin') : tString('commands.sortToggleFolderPin.label')
}
