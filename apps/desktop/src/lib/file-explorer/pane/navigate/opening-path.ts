/**
 * Where a tab's volume opens when it was picked as a whole, naming no folder: the best path
 * (`determineNavigationPath`), as the background correction and a fresh SFTP connect both
 * want it.
 *
 * ❗ A saved SFTP server's home folder is known only once it connected, so a pick commits the
 * root and marks the tab `picked`. The mark is what tells that root from one somebody asked
 * for (a restored tab, Go to path, an agent), which the connect has to keep.
 */

import { getActiveTab } from '../../tabs/tab-state-manager.svelte'
import type { TabState } from '../../tabs/tab-types'
import type { DetermineNavigationPathArgs } from '../../navigation/path-navigation'
import { volumeScheme } from '#lib/volume-scheme.js'
import type { NavigateDeps } from './navigate-commit'

/** A volume switch, as the best-path resolver reads it: `targetPath` is the root for a plain pick. */
export function bestPathArgs(
  deps: NavigateDeps,
  pane: 'left' | 'right',
  to: { volumeId: string; volumePath: string; targetPath: string; exact: boolean },
): DetermineNavigationPathArgs {
  const other = deps.otherPane(pane)
  return {
    ...to,
    otherPane: { otherPaneVolumeId: deps.getPaneVolumeId(other), otherPanePath: deps.getPanePath(other) },
    landing: () => deps.getVolumeLanding(to.volumeId),
    connectionState: deps.getVolumeConnectionStateById(to.volumeId),
  }
}

/**
 * What finds the folder the pane's picked SFTP server opens at, or `null` when the pane was
 * sent where it stands. Call it once the server is live. ❗ While it isn't `null` over an
 * unconnected server, the pane lists nothing (`place-connect.svelte.ts`'s `holdsListing`): a
 * listing of the root, even a refused one, made that root the remembered folder, which then
 * won over the home folder.
 */
export function openingPathOf(deps: NavigateDeps, pane: 'left' | 'right'): (() => Promise<string>) | null {
  const { volumeId, path, picked } = getActiveTab(deps.getTabMgr(pane))
  if (!picked || volumeScheme(volumeId) !== 'sftp') return null
  return () =>
    deps.determineNavigationPath({
      ...bestPathArgs(deps, pane, { volumeId, volumePath: path, targetPath: path, exact: false }),
      // The volume row still says `saved` this soon, and the probes wait by it.
      connectionState: 'direct',
    })
}

/**
 * Whether a listing landing at `path` is only a picked SFTP server's root, shown while its
 * opening folder is still being found: no folder anyone chose, so none to remember.
 */
export function isUndecidedPick(tab: TabState, path: string): boolean {
  return tab.picked === true && path === tab.path && volumeScheme(tab.volumeId) === 'sftp'
}

/**
 * Whether `tab` holds a picked SFTP server's root that no listing ever showed: remembering
 * it as the folder last used there would open the root next time, over the home folder.
 * `goingTo` is the volume being switched to: the server's own id is its connect landing.
 */
export function isUnopenedPick(deps: NavigateDeps, tab: TabState, goingTo: string): boolean {
  if (!tab.picked || volumeScheme(tab.volumeId) !== 'sftp') return false
  return goingTo === tab.volumeId || deps.getVolumeConnectionStateById(tab.volumeId) === 'saved'
}
