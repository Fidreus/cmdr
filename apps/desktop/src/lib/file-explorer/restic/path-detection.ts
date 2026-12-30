/**
 * Spotting paths inside a restic repo's snapshot view.
 *
 * A pane shows a `Browse snapshots` folder inside a restic repo; everything
 * from that component down is served by the backend's restic volume, not the
 * disk. Lexical only, like the backend's `restic_route`
 * (`crates/cmdr-restic/src/path.rs`): the FIRST `Browse snapshots` component
 * marks the view, and the repo is the folder holding it. Keep the two in sync.
 *
 * A real folder of that name outside a repo matches too, until a pane has opened it: the listing
 * loader asks the backend then (`../pane/volume/plain-folders.svelte.ts`).
 */

import { isKnownPlainFolder } from '../pane/volume/plain-folders.svelte'

/** The view folder's name. A path component, so it stays English in every locale. */
export const RESTIC_VIEW_FOLDER_NAME = 'Browse snapshots'

const SEPARATOR = '/'

/**
 * Index of the first view component in a path's `/`-split components, or -1,
 * so a caller can order the view against other routed boundaries.
 */
export function resticViewComponentIndex(components: readonly string[]): number {
  return components.findIndex(
    (name, index) => name === RESTIC_VIEW_FOLDER_NAME && !isKnownPlainFolder(components, index + 1),
  )
}

/** Whether `path` runs through a restic repo's snapshot view. */
export function isVirtualResticPath(path: string): boolean {
  return resticViewComponentIndex(path.split(SEPARATOR)) !== -1
}

/** The repo folder `path` browses into, or `null` when it's outside every view. */
export function resticRepoRoot(path: string): string | null {
  const components = path.split(SEPARATOR)
  const index = resticViewComponentIndex(components)
  if (index === -1) return null
  return components.slice(0, index).join(SEPARATOR) || SEPARATOR
}
