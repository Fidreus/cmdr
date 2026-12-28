/**
 * Folders with a sort of their own ("Always sort this folder by size, descending", #713): the pins,
 * and the one place that answers which sort a folder shows.
 *
 * A pin belongs to the FOLDER (volume id plus path), ❌ never to the tab: the tab keeps its own sort,
 * and a pinned folder shows the pin over it. So every reader that wants what a pane shows asks
 * {@link sortForFolder}, and every reader that carries a tab forward (persistence, a new tab, a pane
 * swap) keeps reading the tab.
 *
 * Only the folder itself: its subfolders show the tab's sort. Pins stay until the user drops them,
 * whether the folder is there or not (an unplugged disk's come back with it), and a renamed or moved
 * folder leaves its pin behind.
 */

import { SvelteMap } from 'svelte/reactivity'
import { loadFolderSortPins, saveFolderSortPins, type PersistedFolderSort } from '#lib/app-status-store.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { toCanonical } from '#lib/path/canonical.js'
import { samePath, type CaseRule } from '#lib/path/grammar.js'
import { getVolumes } from '#lib/stores/volume-store.svelte.js'
import { getHomeFolder } from '#lib/tauri-commands/index.js'
import type { Location } from '#lib/tauri-commands/index.js'
import type { SortColumn, SortOrder } from '../../types'
import { capabilitiesForPane } from '../volume/volume-capabilities'

const log = getAppLogger('fileExplorer')

/** A column and a direction: a tab's own sort, a pin, or what a pane shows. */
export interface PaneSort {
  sortBy: SortColumn
  sortOrder: SortOrder
}

/** The pins by {@link keyOf}. */
const pins = new SvelteMap<string, PersistedFolderSort>()

/** What a `~` in a tab's path stands for, so `~` and the home folder's full path are one folder. */
let homeFolder = ''

/** The stored pins were read, so saving can't drop any the user has. */
let loaded = false

/** The folder's one spelling: `~` expanded, no trailing slash. */
function canonicalPath(path: string): string {
  const expanded = homeFolder !== '' && (path === '~' || path.startsWith('~/')) ? toCanonical(path, homeFolder) : path
  return expanded.length > 1 && expanded.endsWith('/') ? expanded.slice(0, -1) : expanded
}

/** A volume id holds no line break, so it can't run into the path. */
function keyOf({ volumeId, path }: Location): string {
  return `${volumeId}\n${canonicalPath(path)}`
}

/** Whether the volume tells `Downloads` from `downloads`; exact for one the list doesn't hold. */
function caseRuleOf(volumeId: string): CaseRule {
  return { caseSensitive: getVolumes().find((volume) => volume.id === volumeId)?.caseSensitive ?? true }
}

/**
 * The folder's pin, exact spelling first, then in any case where the volume folds it: a typed
 * `~/downloads` opens as typed. ❗ Compared here, ❌ never folded into the key: the rule comes from the
 * volume list, which an unplugged disk has left.
 */
function findPin(folder: Location): PersistedFolderSort | undefined {
  const exact = pins.get(keyOf(folder))
  if (exact !== undefined) return exact
  for (const pin of pins.values()) if (isSameFolder(pin, folder)) return pin
  return undefined
}

/** Reads the stored pins. Await it before the first listing starts, or a pinned folder opens in the tab's sort. */
export async function initFolderSortPins(): Promise<void> {
  try {
    const [home, stored] = await Promise.all([getHomeFolder(), loadFolderSortPins()])
    homeFolder = home
    pins.clear()
    for (const pin of stored) pins.set(keyOf(pin), pin)
    loaded = true
  } catch (error) {
    log.warn("Couldn't read which folders have a sort of their own: {error}", { error })
  }
}

/** Saves every pin. Not debounced: a pin moves on a menu pick or a header click, never in a burst. */
function save(): void {
  if (!loaded) {
    log.warn("Not saving a folder's sort: the stored ones couldn't be read, and saving would drop them")
    return
  }
  void saveFolderSortPins([...pins.values()]).catch((error: unknown) => {
    log.warn("Couldn't save which folders have a sort of their own: {error}", { error })
  })
}

/** Whether `a` and `b` name one folder. */
export function isSameFolder(a: Location, b: Location): boolean {
  if (a.volumeId !== b.volumeId) return false
  return samePath(canonicalPath(a.path), canonicalPath(b.path), caseRuleOf(a.volumeId))
}

/**
 * Whether the place can have a sort of its own: a folder, on a disk or a server or inside an archive.
 * Search results have no folder behind them, and the Servers list and a server's shares aren't folders.
 */
export function canPinFolderSort({ volumeId, path }: Location): boolean {
  const { kind, hasBackendListing } = capabilitiesForPane(volumeId, path)
  return hasBackendListing && kind !== 'network' && kind !== 'share-list'
}

/** The folder's own sort, or `null` for a folder that follows its tab. Reactive. */
export function folderSortPin(folder: Location): PaneSort | null {
  const pin = findPin(folder)
  return pin === undefined ? null : { sortBy: pin.sortBy, sortOrder: pin.sortOrder }
}

/** The sort `folder` shows in a tab that sorts by `tabSort`. Reactive. */
export function sortForFolder(folder: Location, tabSort: PaneSort): PaneSort {
  return folderSortPin(folder) ?? tabSort
}

/** Gives `folder` its own sort, or changes the one it has. */
export function pinFolderSort(folder: Location, { sortBy, sortOrder }: PaneSort): void {
  const { volumeId, path } = findPin(folder) ?? folder
  pins.set(keyOf({ volumeId, path }), { volumeId, path: canonicalPath(path), sortBy, sortOrder })
  save()
}

/** Drops the folder's own sort, so it shows its tab's again. */
export function unpinFolderSort(folder: Location): void {
  const pin = findPin(folder)
  if (pin !== undefined && pins.delete(keyOf(pin))) save()
}

/** Test-only: back to no pins, nothing read. */
export function _resetForTesting(): void {
  pins.clear()
  homeFolder = ''
  loaded = false
}
