/**
 * The files being edited, as this window knows them. State and the questions asked of it, nothing
 * that talks to the backend: `remote-edit-host.ts` feeds it, `remote-edit-actions.ts` acts on it.
 *
 * ❗ Module state on purpose: `StatusCorner` can mount in two places and its suites mount it with
 * nothing stubbed, so no component may own or subscribe to any of this.
 */

import type { PutBackCheck, PutBackRefusal, PutBackTarget, RemoteEdit, RemoteEditOrphan } from '#lib/ipc/bindings.js'
import { getVolumes } from '#lib/stores/volume-store.svelte.js'
import type { PendingWish } from './edit-news'

/** The dialog about one file in the list. Its facts are read live, so it follows the file and goes with it. */
export interface EditDialog {
  kind: 'conflict' | 'stop'
  sessionId: string
}

export type PutBackPhase =
  /** Looking at the server, which can take a while. */
  | { type: 'checking' }
  | { type: 'asking'; check: PutBackCheck }
  /** From the operation log, which answers once it's done. */
  | { type: 'working'; check: PutBackCheck }
  | { type: 'refused'; why: PutBackRefusal }

export interface PutBackFlow {
  target: PutBackTarget
  /** Known from the start for a file in the list, from the check for the operation log. */
  fileName: string | null
  phase: PutBackPhase
}

interface RemoteEditState {
  sessions: RemoteEdit[]
  orphans: RemoteEditOrphan[]
  /** The corner item's list is on screen. */
  listOpen: boolean
  /** The file whose row the list opens on, `null` for the first. */
  listFocus: string | null
  dialog: EditDialog | null
  /** The file whose row the open question came from, so the list comes back after it. */
  askedFrom: string | null
  putBack: PutBackFlow | null
}

const EMPTY: RemoteEditState = {
  sessions: [],
  orphans: [],
  listOpen: false,
  listFocus: null,
  dialog: null,
  askedFrom: null,
  putBack: null,
}

export const remoteEditState = $state<RemoteEditState>({ ...EMPTY })

/** What the lists alone can't say. Nothing renders from it but a server's name, read with the session. */
/* eslint-disable svelte/prefer-svelte-reactivity -- bookkeeping beside the state; every reader re-runs off the list that changed it */
export const editMemory = {
  wishes: new Map<string, PendingWish>(),
  /** Volume id → what its server was called, for while it's away. */
  serverNames: new Map<string, string>(),
}
/* eslint-enable svelte/prefer-svelte-reactivity */

/** What the corner counts and the list shows. */
export function listedEdits(): RemoteEdit[] {
  return remoteEditState.sessions.filter((edit) => edit.listed)
}

export function editById(sessionId: string): RemoteEdit | undefined {
  return remoteEditState.sessions.find((edit) => edit.sessionId === sessionId)
}

export function editAt(volumeId: string, path: string): RemoteEdit | undefined {
  return remoteEditState.sessions.find((edit) => edit.volumeId === volumeId && edit.path === path)
}

/** The server's name now, else the one it had, else the location picker's. A zip's comes with every list. */
export function serverNameOf({
  volumeId,
  serverName,
  place,
}: Pick<RemoteEdit, 'volumeId' | 'serverName' | 'place'>): string | null {
  if (place === 'zip') return serverName
  return (
    serverName ??
    editMemory.serverNames.get(volumeId) ??
    getVolumes().find((volume) => volume.id === volumeId)?.name ??
    null
  )
}

/** Which of the quit prompt's edits have reached their server since it opened. */
export function uploadedEditIds(edits: readonly { sessionId: string }[]): string[] {
  return edits.map((edit) => edit.sessionId).filter((sessionId) => editById(sessionId)?.hasUnsent === false)
}

/** Takes in a new list: remembers what later ones may leave out, and closes what it emptied. */
export function adoptEdits(sessions: RemoteEdit[], orphans: RemoteEditOrphan[]): void {
  for (const edit of sessions) {
    if (edit.serverName !== null && edit.place !== 'zip') editMemory.serverNames.set(edit.volumeId, edit.serverName)
  }
  remoteEditState.sessions = sessions
  remoteEditState.orphans = orphans
  if (!sessions.some((edit) => edit.listed)) closeRemoteEditList()
  const { dialog } = remoteEditState
  if (dialog !== null && !dialogStands(dialog)) remoteEditState.dialog = null
}

/** A question whose answer is no longer wanted goes: the conflict is over, or the file left. */
function dialogStands({ kind, sessionId }: EditDialog): boolean {
  const edit = editById(sessionId)
  if (edit === undefined) return false
  if (kind === 'conflict') return edit.status.type === 'conflict'
  // Everything landed while the person was reading. They pressed Stop; the row's button still does it.
  return edit.hasUnsent && edit.status.type !== 'ending'
}

export function openRemoteEditList(focus: string | null = null): void {
  remoteEditState.listFocus = focus
  remoteEditState.listOpen = true
}

export function closeRemoteEditList(): void {
  remoteEditState.listOpen = false
  remoteEditState.listFocus = null
}

/** Hands over from the list, which would cover it, to a question about one of its files. */
export function leaveListFor(sessionId: string): void {
  closeRemoteEditList()
  remoteEditState.askedFrom = sessionId
}

/** For the host's teardown and for tests. */
export function resetRemoteEdits(): void {
  Object.assign(remoteEditState, EMPTY, { sessions: [], orphans: [] })
  editMemory.wishes.clear()
  editMemory.serverNames.clear()
}
