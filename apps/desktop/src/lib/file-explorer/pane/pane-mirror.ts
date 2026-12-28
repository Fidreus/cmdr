/**
 * "Copy path from <source> to <target> pane" (⌘→ / ⌘←, and a folder row's "Open in other pane"):
 * mirror the source pane's location (volume + path) into the target pane WITHOUT shifting keyboard
 * focus. Lifted out of `DualPaneExplorer`; the component keeps the one-line `export function
 * copyPathBetweenPanes` delegate.
 *
 * When the source pane is focused, the cursor refines the destination. The row is RE-READ
 * (`refreshCursorEntry`): the displayed copy runs a debounce behind a cursor move.
 *
 * - A folder opens where Enter would take it (`folderTabLocation`: `redirectToPath` first, a
 *   search result on the volume holding it).
 * - A file in search results opens the folder holding it, with the cursor on the file. Any other
 *   file, and `..`, keep the pane's own folder.
 * - On the Servers list, an SMB server opens its share list (the row's own path), any other
 *   server's row the Servers list. On a server's share list, the target opens the same list and
 *   mounts the share once it lands (`share-list-arrival.svelte.ts`), ❌ never the share's
 *   `smb://` path, which is mounted, not navigated to.
 *
 * `followCursor: false` skips that refinement: Clone pane (`pane.clone`, ⌘⇧C, Total Commander's
 * "Target = Source") copies the location exactly. All navigation uses `source: 'mirror'`, which
 * keeps focus on the source pane (no focus shift, L1); `restoreFocus` re-anchors STORE focus to
 * wherever it is at that moment, so a user who moved during a read stays where they went. A read
 * or resolve is dropped when a later mirror overtook it, or the target pane went elsewhere meanwhile.
 */

import { tick } from 'svelte'
import { getAppLogger } from '#lib/logging/logger.js'
import { lastName, parentOrRoot } from '#lib/path/grammar.js'
import type { Location } from '#lib/tauri-commands/index.js'
import { resolveLocationOrToast } from '../navigation/navigate-and-select'
import { folderTabLocation } from '../tabs/open-folder-in-tab'
import type { NetworkHost } from '../types'
import type { ShareToMount } from './servers/share-list-arrival.svelte'
import type { NavigateIntent, NavigateResult } from './navigate/navigate'
import type { CopyPathBetweenPanesArgs, FilePaneAPI } from './types'
import { capabilitiesForPane } from './volume/volume-capabilities'
import { shareListHostAt } from '../network/share-list-label'
import { NETWORK_VOLUME_PATH } from './navigate/navigate-refusals'

const log = getAppLogger('navigation')

export interface PaneMirrorDeps {
  navigate: (intent: NavigateIntent) => NavigateResult
  getPaneRef: (pane: 'left' | 'right') => FilePaneAPI | undefined
  getPaneVolumeId: (pane: 'left' | 'right') => string
  getPanePath: (pane: 'left' | 'right') => string
  getFocusedPane: () => 'left' | 'right'
  setFocusedPane: (pane: 'left' | 'right') => void
  /** Lands `paneRef`'s cursor on the row named `name`, leaving focus where it is. */
  moveCursorByName: (paneRef: FilePaneAPI, name: string) => Promise<boolean>
}

export interface PaneMirror {
  copyPathBetweenPanes: (args: CopyPathBetweenPanesArgs) => void
  /** Takes `target` to `host`'s share list, mounting `share` once it lands when named, keeping focus where it is. */
  openShareList: (target: 'left' | 'right', host: NetworkHost, share: ShareToMount) => void
}

export function createPaneMirror(deps: PaneMirrorDeps): PaneMirror {
  let latestMirror = 0

  function paneShows(pane: 'left' | 'right', { volumeId, path }: Location): boolean {
    return deps.getPaneVolumeId(pane) === volumeId && deps.getPanePath(pane) === path
  }

  /**
   * Claims the latest mirror: the answer says whether it still holds, with no later one started
   * and `target` where it was, or where it was already headed: a load lands in the tab only when
   * its listing does, so a quick second ⌘→ sees the first one's folder arrive during its own read.
   * A late answer never pulls back a pane the user has since moved.
   */
  function claimMirror(target: 'left' | 'right'): () => boolean {
    const mine = ++latestMirror
    const volumeId = deps.getPaneVolumeId(target)
    const expected = [deps.getPanePath(target), deps.getPaneRef(target)?.getCurrentPath()]
    return () =>
      mine === latestMirror && deps.getPaneVolumeId(target) === volumeId && expected.includes(deps.getPanePath(target))
  }

  /** Runs a mirror that reads first. A rejected read mirrors nothing, and isn't worth an error report. */
  function runDetached(mirror: Promise<void>): void {
    mirror.catch((error: unknown) => {
      log.debug("Couldn't mirror the pane: {error}", { error })
    })
  }

  /** Restore focus to a pane after a target-pane state change so the user keeps working where they were. */
  function restoreFocus(pane: 'left' | 'right'): void {
    if (deps.getFocusedPane() !== pane) {
      deps.setFocusedPane(pane)
      // focusedPane persistence fires from the subscriber's focus effect.
    }
  }

  /** Mirror a location to a target pane without shifting focus. `null`: it already shows it. */
  function mirrorLocalStateToPane(target: 'left' | 'right', location: Location): NavigateResult | null {
    const originalFocused = deps.getFocusedPane()
    // Keep the same-volume same-path no-op: routing it through `{ location }`
    // would `navigateToPath(samePath)` — a redundant listing reload with
    // cursor/selection churn. The `{ location }` arm subsumes the other two
    // branches (cross-volume → switch, same-volume different path → in-place).
    if (paneShows(target, location)) {
      restoreFocus(originalFocused)
      return null
    }
    // `source: 'mirror'` keeps focus on the source pane (no focus shift, L1).
    const result = deps.navigate({ pane: target, to: { goTo: location }, source: 'mirror' })
    restoreFocus(originalFocused)
    return result
  }

  /** The Servers list in `target`: a volume select, which always lands on it, never a remembered share list. */
  function mirrorServersList(target: 'left' | 'right'): void {
    const originalFocused = deps.getFocusedPane()
    deps.navigate({
      pane: target,
      to: { selectVolume: { volumeId: 'network', path: NETWORK_VOLUME_PATH } },
      source: 'mirror',
    })
    restoreFocus(originalFocused)
  }

  /** Opens `host`'s share list in `target` without shifting focus, mounting `share` once it lands. */
  function openShareList(target: 'left' | 'right', host: NetworkHost, share: ShareToMount): void {
    const originalFocused = deps.getFocusedPane()
    deps.getPaneRef(target)?.openShareList(host, share)
    restoreFocus(originalFocused)
  }

  function copyPathBetweenPanes({ source, target, followCursor }: CopyPathBetweenPanesArgs): void {
    // The cursor refines the destination only on a focused source, and only when asked.
    const refineByCursor = followCursor !== false && deps.getFocusedPane() === source
    mirrorPane(source, target, refineByCursor)
  }

  /** Opens `filePath`'s folder in `target` with the cursor on the file. */
  async function revealFileInPane(target: 'left' | 'right', filePath: string, isCurrent: () => boolean): Promise<void> {
    const location = await resolveLocationOrToast(parentOrRoot(filePath))
    if (!location || !isCurrent()) return
    const result = mirrorLocalStateToPane(target, location)
    if (result?.status === 'refused') return
    const name = lastName(filePath)
    try {
      await result?.settled
      // A volume switch or a pinned tab's fork mounts its listing on the next flush.
      await tick()
      await deps.getPaneRef(target)?.whenLoadSettles()
      const targetPaneRef = deps.getPaneRef(target)
      // Only in the folder it opened: another one can hold a file of the same name.
      if (targetPaneRef && paneShows(target, location)) await deps.moveCursorByName(targetPaneRef, name)
    } catch (error) {
      // The pane is in the right folder; the cursor is the bonus.
      log.debug('Mirrored the folder but not the cursor onto {name}: {error}', { name, error })
    }
  }

  /** The focused source's mirror: its cursor row, read fresh, refines where the target goes. */
  async function mirrorCursorRow(args: {
    sourcePaneRef: FilePaneAPI
    target: 'left' | 'right'
    shown: Location
    isSearchResults: boolean
    isCurrent: () => boolean
  }): Promise<void> {
    const { sourcePaneRef, target, shown, isSearchResults, isCurrent } = args
    const entry = await sourcePaneRef.refreshCursorEntry()
    if (!isCurrent()) return
    // A row is shown but the read refused it (the rows kept changing), and has said so: ❌ don't
    // fall back to the pane's own folder, which isn't what was asked for.
    if (!entry && sourcePaneRef.getCursorEntry()) return
    if (entry && entry.name !== '..') {
      if (entry.isDirectory) {
        const location = await folderTabLocation(entry, { volumeId: shown.volumeId, isSearchResults })
        if (location && isCurrent()) mirrorLocalStateToPane(target, location)
        return
      }
      if (isSearchResults) {
        await revealFileInPane(target, entry.path, isCurrent)
        return
      }
    }
    mirrorLocalStateToPane(target, shown)
  }

  function mirrorPane(source: 'left' | 'right', target: 'left' | 'right', sourceFocused: boolean): void {
    if (source === target) return
    const sourcePaneRef = deps.getPaneRef(source)
    if (!sourcePaneRef) return

    const sourceVolumeId = deps.getPaneVolumeId(source)
    const sourcePath = deps.getPanePath(source)
    const sourceKind = capabilitiesForPane(sourceVolumeId, sourcePath).kind
    const shown = { volumeId: sourceVolumeId, path: sourcePath }
    const isCurrent = claimMirror(target)

    // The Servers list: an SMB server under the cursor opens its share list, which IS the row's
    // path; anything else (a one-place server, whose path is on another volume) the Servers
    // list. Re-read, like the share list's row below.
    if (sourceKind === 'network') {
      const read = sourceFocused ? sourcePaneRef.refreshCursorEntry() : Promise.resolve(null)
      runDetached(
        read.then((entry) => {
          if (!isCurrent()) return
          if (entry?.serverMeta?.protocol === 'smb') {
            mirrorLocalStateToPane(target, { volumeId: sourceVolumeId, path: entry.path })
          } else mirrorServersList(target)
        }),
      )
      return
    }

    // A server's share list: the same list, mounting the share under the cursor. The row is
    // RE-READ (`refreshCursorEntry`): the displayed copy runs a debounce behind a cursor move,
    // so a move then a copy at once would name `..` and mount nothing.
    if (sourceKind === 'share-list') {
      const host = shareListHostAt(sourceVolumeId, sourcePath)
      if (!host) {
        mirrorLocalStateToPane(target, shown)
        return
      }
      const read = sourceFocused ? sourcePaneRef.refreshCursorEntry() : Promise.resolve(null)
      runDetached(
        read.then((entry) => {
          if (!isCurrent()) return
          openShareList(target, host, entry && entry.name !== '..' ? { mount: entry.name } : {})
        }),
      )
      return
    }

    if (!sourceFocused) {
      mirrorLocalStateToPane(target, shown)
      return
    }
    const isSearchResults = sourceKind === 'search-results'
    runDetached(mirrorCursorRow({ sourcePaneRef, target, shown, isSearchResults, isCurrent }))
  }

  return { copyPathBetweenPanes, openShareList }
}
