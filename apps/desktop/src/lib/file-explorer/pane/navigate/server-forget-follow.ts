/**
 * Remembered paths following a saved SMB server out of the app (`server-forgotten`, emitted by
 * `forget_saved_smb_host` in `src-tauri/src/commands/servers.rs`).
 *
 * `lastUsedPaths` is where a switch onto a place lands. Without this, Forget left those paths in
 * place, so the server added again opened its share inside the folder a pane last used there,
 * and Servers reopened its share list. Each of the server's places loses its remembered path, and
 * Servers loses its own when it points at one of the server's share lists.
 *
 * The twin of `server-move-follow.ts` (a server that moved keeps its paths under new ids). Each
 * window's explorer subscribes on its own; both steps are idempotent, so two windows agree.
 */

import type { ServerForgotten } from '#lib/ipc/bindings.js'

/** The Servers list's volume id, which remembers the share list a pane last showed. */
const NETWORK_VOLUME_ID = 'network'

export interface ServerForgetFollowDeps {
  getLastUsedPath: (volumeId: string) => Promise<string | undefined>
  forgetLastUsedPath: (volumeId: string) => Promise<void>
}

/** Whether `path` is the share list at `shareList`, or anywhere under it, by whole components. */
function isOnShareList(path: string, shareList: string): boolean {
  const base = shareList.replace(/\/+$/, '')
  return path.replace(/\/+$/, '') === base || path.startsWith(`${base}/`)
}

/** Forgets every path remembered on the server's places, and Servers' when it's on the server. */
export async function followServerForget(forgotten: ServerForgotten, deps: ServerForgetFollowDeps): Promise<void> {
  for (const volumeId of forgotten.volumeIds) {
    await deps.forgetLastUsedPath(volumeId)
  }
  const serversPath = await deps.getLastUsedPath(NETWORK_VOLUME_ID)
  if (
    serversPath !== undefined &&
    forgotten.shareListPaths.some((shareList) => isOnShareList(serversPath, shareList))
  ) {
    await deps.forgetLastUsedPath(NETWORK_VOLUME_ID)
  }
}
