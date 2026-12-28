/**
 * Where a drop lands, and whether it may land there. Pure, and the ONE place both questions are
 * answered: the drag's hover (highlight, overlay label, cursor) and the drop itself ask the same
 * {@link judgeDrop}, so a drag never promises what its drop won't do.
 */

import { toCanonical } from '#lib/path/canonical.js'
import type { Location } from '#lib/tauri-commands/index.js'
import { answersNow } from '../navigation/connection-state'
import { checkTransferDestinationGuard } from '../pane/file-operations/transfer-entry'
import { capabilitiesForPane } from '../pane/volume/volume-capabilities'
import { getActiveTab, getAllTabs, type TabManager } from '../tabs/tab-state-manager.svelte'
import type { TabState } from '../tabs/tab-types'
import type { VolumeInfo } from '../types'
import type { DragOrigin } from './drag-drop'
import type { DropTarget } from './drop-target-hit-testing'
import { isInvalidSelfDescendantDrop } from './drop-target-validation'

/**
 * The folder a drop writes into, and the pane its transfer lands in. Resolved once, at the drop:
 * a promised file arrives later, and by then the tab may show another folder or be gone.
 */
export interface DropDestination extends Location {
  pane: 'left' | 'right'
}

/** What a target is resolved against. */
export interface DropDestinationContext {
  getTabMgr: (pane: 'left' | 'right') => TabManager
  /** The home folder, or empty until it's known: `~` stays as it is meanwhile. */
  home: string
}

/**
 * A pane's or tab's path, spelled the way the dragged paths are. A pane can sit at `~` (a first
 * run, the Home shortcut), and the volume match (Move or Copy) and the descendant check would
 * compare two spellings of one folder.
 */
export function canonicalDropPath(path: string, home: string): string {
  if (!home || !path.startsWith('~')) return path
  try {
    return toCanonical(path, home)
  } catch {
    return path
  }
}

/** The tab a target stands for: the one it names, or the pane's active one. `null` for a folder row, or a tab that closed. */
function tabOf(target: DropTarget, context: DropDestinationContext): TabState | null {
  if (target.type === 'folder') return null
  const mgr = context.getTabMgr(target.paneId)
  if (target.type === 'pane') return getActiveTab(mgr)
  return getAllTabs(mgr).find((tab) => tab.id === target.tabId) ?? null
}

/** Where a drop on `target` writes: the folder row, the tab's folder, or the pane's own. */
export function dropDestinationOf(target: DropTarget, context: DropDestinationContext): DropDestination | null {
  const { paneId } = target
  if (target.type === 'folder') {
    return { pane: paneId, volumeId: getActiveTab(context.getTabMgr(paneId)).volumeId, path: target.path }
  }
  const tab = tabOf(target, context)
  return tab && { pane: paneId, volumeId: tab.volumeId, path: canonicalDropPath(tab.path, context.home) }
}

/** What decides whether a tab nobody is looking at can be written to, or opened. */
type HiddenTab = Pick<TabState, 'volumeId' | 'path' | 'unreachable'>

/** Whether the tab's volume is here and answering: listed, and with a live session where it needs one. */
function isTabVolumeUp(tab: HiddenTab, volumes: VolumeInfo[]): boolean {
  if (tab.unreachable) return false
  const volume = volumes.find((v) => v.id === tab.volumeId)
  return volume !== undefined && answersNow(volume)
}

/**
 * Whether an inactive tab's folder can take a drop. Stricter than a pane, which shows its state:
 * a pane that refuses says why in an alert, while a tab says "Can't drop here" before the drop. So
 * the volume has to be up, and the folder writable by the same guard every transfer runs.
 */
export function canTabTakeDrop(tab: HiddenTab, volumes: VolumeInfo[]): boolean {
  return (
    isTabVolumeUp(tab, volumes) &&
    capabilitiesForPane(tab.volumeId, tab.path).canWrite &&
    checkTransferDestinationGuard(tab.volumeId, volumes, tab.path).ok
  )
}

/**
 * Whether holding a drag over the tab may open it. Wider than {@link canTabTakeDrop}: search
 * results and a read-only folder open, since the person may only want a look, or a folder in it.
 * ❌ Never one whose opening could start a connection: the Servers list, a server's share list, and
 * a volume that isn't up.
 */
export function canTabSpringOpen(tab: HiddenTab, volumes: VolumeInfo[]): boolean {
  const { kind } = capabilitiesForPane(tab.volumeId, tab.path)
  if (kind === 'network' || kind === 'share-list') return false
  // The results are Cmdr's own snapshot: no volume stands behind the tab.
  if (kind === 'search-results') return !tab.unreachable
  return isTabVolumeUp(tab, volumes)
}

export type DropVerdict =
  | { kind: 'accepted'; destination: DropDestination }
  /** Outside both panes, or on a tab that closed meanwhile. */
  | { kind: 'noTarget' }
  /** Back where the drag started, with nothing to do. */
  | { kind: 'sameTab' }
  /** A tab whose folder can't take files. */
  | { kind: 'refusedTab' }
  /** Onto a dragged item, or inside one. */
  | { kind: 'selfDescendant' }

export interface DropJudgment extends DropDestinationContext {
  target: DropTarget | null
  /** The dragged paths, as their own volume knows them. */
  sourcePaths: string[]
  /** The tab the drag started in, or `null` for another app's drag. */
  origin: DragOrigin | null
  /** The person forced a copy (`isForcedCopyDrag`). */
  isForcedCopy: boolean
  volumes: VolumeInfo[]
}

/**
 * True when the drop lands on the very tab the drag started in, still showing the folder it showed
 * then. An aborted drag ends exactly there. A tab that moved to another folder mid-drag is a real
 * destination, so the drop runs.
 */
function isBackWhereItStarted({ target, origin, ...context }: DropJudgment): boolean {
  if (!target || !origin) return false
  const tab = tabOf(target, context)
  if (tab?.id !== origin.tabId) return false
  return canonicalDropPath(tab.path, context.home) === canonicalDropPath(origin.path, context.home)
}

/**
 * What a drop on `target` does. A drop back where it started stays silent unless a copy is forced,
 * which duplicates in place. Keyed on the FORCED copy, ❌ never on the resolved operation: Copy is
 * also what `pickDropOperation` falls back to when the source volume can't be resolved, and that
 * must not turn a slip into a duplicate.
 */
export function judgeDrop(judgment: DropJudgment): DropVerdict {
  const { target, volumes } = judgment
  if (!target) return { kind: 'noTarget' }
  if (!judgment.isForcedCopy && isBackWhereItStarted(judgment)) return { kind: 'sameTab' }
  const destination = dropDestinationOf(target, judgment)
  if (!destination) return { kind: 'noTarget' }
  if (target.type === 'tab') {
    const tab = tabOf(target, judgment)
    if (!tab || !canTabTakeDrop(tab, volumes)) return { kind: 'refusedTab' }
  }
  if (isInvalidSelfDescendantDrop(destination.path, judgment.sourcePaths)) return { kind: 'selfDescendant' }
  return { kind: 'accepted', destination }
}
