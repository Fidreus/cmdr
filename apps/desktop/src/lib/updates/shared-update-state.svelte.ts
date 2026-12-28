/**
 * How the main window's update goes, for the Settings window. Each window has its own `updateState`, and an update after
 * a choice about the license runs in the main one, which outlives Settings. `DETAILS.md` § Held by the license.
 */

import { emitTo, listen, type UnlistenFn } from '@tauri-apps/api/event'
import { getAppLogger } from '#lib/logging/logger.js'
import { updateState } from './update-state.svelte'
import type { UpdateStatusReadable } from './update-status-text'

const UPDATE_STATE_EVENT = 'update-state'

const log = getAppLogger('updater')

/** Tells Settings where the update stands now. Nobody hears it while that window is closed. */
export function announceUpdateState(): void {
  const { status, failure, managed, license, unwritable, noBuild, updatesElsewhere, previousVersion, nextVersion } =
    $state.snapshot(updateState)
  const state: UpdateStatusReadable = {
    status,
    failure,
    managed,
    license,
    unwritable,
    noBuild,
    updatesElsewhere,
    previousVersion,
    nextVersion,
  }
  emitTo('settings', UPDATE_STATE_EVENT, state).catch((error: unknown) => {
    log.warn("Couldn't tell Settings how the update goes: {error}", { error })
  })
}

/** Announces every change until the returned function is called. The main window only. */
export function shareUpdateState(): () => void {
  return $effect.root(() => {
    $effect(announceUpdateState)
  })
}

export function onSharedUpdateState(handler: (state: UpdateStatusReadable) => void): Promise<UnlistenFn> {
  return listen<UpdateStatusReadable>(UPDATE_STATE_EVENT, (event) => {
    handler(event.payload)
  })
}
