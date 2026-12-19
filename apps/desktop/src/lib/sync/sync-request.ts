/**
 * Turns ⌥⇧F5 (or a tool's `propose_sync`) into the dialog's request: each side's folder is the
 * tool's, else its pane's. Pure, so the handler stays a pass-through and the refusal is tested.
 *
 * A pane that shows no folder has nothing to compare: the Servers list and a server's share list
 * (the `network` volume) and a search's results. An archive, the `.git` portal, or a restic
 * snapshot IS a folder the backend can walk; it refuses to WRITE there, which the review says.
 */

import type { CompareOptions, SyncLocation, SyncMode, SyncSide } from '#lib/tauri-commands/sync.js'
import type { Initiator } from '#lib/tauri-commands/index.js'
import type { SyncDialogRequest } from './sync-trigger.svelte'

/** A pane's location as `ExplorerAPI.getPaneLocation` answers it. */
export interface PaneLocation {
  volumeId: string
  path: string
}

/** The volume kinds a pane can show that aren't a folder (`volume-capabilities.ts`). */
export type PaneKind = string

/** What a tool's `mcp-sync` asked, parsed (`routes/(main)/mcp-listeners.ts`), or nothing for a person. */
export interface SyncAsk {
  left?: SyncLocation
  right?: SyncLocation
  mode?: SyncMode
  options?: CompareOptions
  /** The id the backend holds a tool's proposal under, which `sync_open` points at. */
  proposal?: string
  initiator: Initiator
  guard?: boolean
}

export type SyncRequestAnswer = { ok: true; request: SyncDialogRequest } | { ok: false; side: SyncSide }

const NOT_A_FOLDER: ReadonlySet<PaneKind> = new Set(['network', 'share-list', 'search-results'])

/**
 * The request, or the first side whose pane has no folder. `kindOf` is the pane's capability kind
 * (`capabilitiesForPane(volumeId, path).kind`), asked only for a side the tool didn't name.
 */
export function resolveSyncRequest(
  ask: SyncAsk | undefined,
  paneLocation: (side: SyncSide) => PaneLocation | undefined,
  kindOf: (location: PaneLocation) => PaneKind,
): SyncRequestAnswer {
  /** The tool's folder for `side`, else its pane's when that pane shows one. */
  const folderOf = (side: SyncSide): SyncLocation | null => {
    const named = ask?.[side]
    if (named !== undefined) return named
    const here = paneLocation(side)
    if (here === undefined || here.path === '' || NOT_A_FOLDER.has(kindOf(here))) return null
    return { volumeId: here.volumeId, path: here.path }
  }
  const left = folderOf('left')
  if (left === null) return { ok: false, side: 'left' }
  const right = folderOf('right')
  if (right === null) return { ok: false, side: 'right' }
  return {
    ok: true,
    request: {
      left,
      right,
      mode: ask?.mode,
      options: ask?.options,
      proposal: ask?.proposal ?? null,
      initiator: ask?.initiator ?? 'user',
      guard: ask?.guard ?? false,
    },
  }
}
