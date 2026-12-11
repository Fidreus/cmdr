/**
 * Whether to ask "use F1, F2, and the rest as F-keys in Cmdr?".
 *
 * Pure, because the offer is once-ever: a wrong yes can't be taken back and a
 * wrong no leaves someone's F3–F8 changing brightness and volume with no idea
 * why. The seam that gathers the inputs and raises the toast is
 * `routes/(main)/startup-gates.ts`; everything every offer shares is in
 * `#lib/nudges/nudge-ledger.ts`.
 */

import type { UsersFunctionKeyMode } from '#lib/ipc/bindings.js'
import { nudgeCouldFire, type NudgeContext } from '#lib/nudges/nudge-ledger.js'

/** Everything the decision needs, including the one answer only the backend has. */
export interface FunctionKeysNudgeInputs extends NudgeContext {
  /** `get_function_key_mode()`: what the F-row sends outside Cmdr, read fresh. */
  mode: UsersFunctionKeyMode
  /** `keyboard.standardFunctionKeys`, already on through Settings or MCP. */
  alreadyOn: boolean
}

/**
 * Whether to raise the offer.
 *
 * Only `media` speaks up: a Mac already on standard F-keys has nothing to fix,
 * and `unknown` (no answer, another OS) would ask about something Cmdr can't
 * deliver. No launch-day threshold, unlike the other offers: F-keys are how
 * Cmdr works from the first minute, so a new user meets it as soon as
 * onboarding closes, and someone upgrading on their next launch. The shared
 * cooldown still applies (`#lib/nudges/CLAUDE.md`).
 */
export function shouldShowFunctionKeysNudge(inputs: FunctionKeysNudgeInputs): boolean {
  if (!nudgeCouldFire(inputs, 'fKeyMode')) return false
  if (inputs.alreadyOn) return false
  return inputs.mode === 'media'
}
