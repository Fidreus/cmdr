// Standard F-keys while Cmdr is active (the person's own mode, and the setting's live apply)

import { commands } from '#lib/ipc/bindings.js'
import type { UsersFunctionKeyMode } from '#lib/ipc/bindings.js'
import { getAppLogger } from '#lib/logging/logger.js'

const log = getAppLogger('functionKeys')

/**
 * The person's own F-key mode, read fresh: what the F-row sends outside Cmdr. A backend that
 * can't answer reads as `unknown`, which keeps the one-time prompt quiet. See
 * `src-tauri/src/fkey_mode/CLAUDE.md`.
 */
export async function getFunctionKeyMode(): Promise<UsersFunctionKeyMode> {
  try {
    return await commands.getFunctionKeyMode()
  } catch (e) {
    log.warn("Couldn't read the F-key mode: {error}", { error: e })
    return 'unknown'
  }
}

/** Applies `keyboard.standardFunctionKeys` at once: the backend flips or restores right away. */
export async function setStandardFunctionKeys(enabled: boolean): Promise<void> {
  try {
    await commands.setStandardFunctionKeys(enabled)
  } catch (e) {
    log.warn("Couldn't apply the standard F-keys setting: {error}", { error: e })
  }
}
