/**
 * When the F-keys offer speaks up (`should-show-function-keys-nudge.ts`), and
 * raising and answering it (`function-keys-nudge.ts`,
 * `function-keys-nudge-answer.ts`). The gates every offer shares are covered in
 * `#lib/nudges/nudge-ledger.test.ts`; these rows are this offer's own.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'
import { capabilitiesWith } from '#lib/platform/test-platform.js'
import { emptyNudgeLedger } from '#lib/nudges/nudge-ledger.js'

const mocks = vi.hoisted(() => ({
  addToast: vi.fn(),
  dismissToast: vi.fn(),
  setSetting: vi.fn(),
  trackEvent: vi.fn(),
}))

vi.mock('#lib/ui/toast/index.js', () => ({ addToast: mocks.addToast, dismissToast: mocks.dismissToast }))
vi.mock('#lib/settings/index.js', () => ({ setSetting: mocks.setSetting, getSetting: vi.fn(() => '') }))
vi.mock('#lib/tauri-commands/index.js', () => ({ trackEvent: mocks.trackEvent }))
vi.mock('#lib/intl/messages.svelte.js', () => ({ tString: (key: string) => key }))

import { shouldShowFunctionKeysNudge, type FunctionKeysNudgeInputs } from './should-show-function-keys-nudge'
import { offerStandardFunctionKeys, FUNCTION_KEYS_NUDGE_TOAST_ID } from './function-keys-nudge'
import { acceptFunctionKeys, declineFunctionKeys } from './function-keys-nudge-answer'

const NOW = new Date('2026-12-11T12:00:00Z')

/** An onboarded Mac whose F-row sends media keys: the one case that speaks up. */
const ready: FunctionKeysNudgeInputs = {
  automatedRun: false,
  capabilities: capabilitiesWith('standardFunctionKeys'),
  onboarded: true,
  onboardingShowing: false,
  ledger: emptyNudgeLedger(),
  now: NOW,
  mode: 'media',
  alreadyOn: false,
}

beforeEach(() => {
  vi.clearAllMocks()
})

describe('shouldShowFunctionKeysNudge', () => {
  it('asks a Mac whose F-row sends media keys', () => {
    expect(shouldShowFunctionKeysNudge(ready)).toBe(true)
  })

  it('needs no launch days: a new user meets it as soon as onboarding closes', () => {
    // There's no launch-day input at all; the onboarded flag is the only wait.
    expect(shouldShowFunctionKeysNudge({ ...ready, onboarded: true })).toBe(true)
    expect(shouldShowFunctionKeysNudge({ ...ready, onboarded: false })).toBe(false)
  })

  it('stays quiet on a Mac already sending standard F-keys', () => {
    expect(shouldShowFunctionKeysNudge({ ...ready, mode: 'standard' })).toBe(false)
  })

  it('stays quiet when the mode could not be read', () => {
    expect(shouldShowFunctionKeysNudge({ ...ready, mode: 'unknown' })).toBe(false)
  })

  it('stays quiet when the setting is already on', () => {
    expect(shouldShowFunctionKeysNudge({ ...ready, alreadyOn: true })).toBe(false)
  })

  it('never asks twice', () => {
    const ledger = { ...emptyNudgeLedger(), fKeyMode: '2026-01-01T00:00:00.000Z' }
    expect(shouldShowFunctionKeysNudge({ ...ready, ledger })).toBe(false)
  })

  it('waits out the shared cooldown after another offer', () => {
    const ledger = { ...emptyNudgeLedger(), dockPin: new Date(NOW.getTime() - 60_000).toISOString() }
    expect(shouldShowFunctionKeysNudge({ ...ready, ledger })).toBe(false)
  })

  it('stays quiet off macOS', () => {
    expect(shouldShowFunctionKeysNudge({ ...ready, capabilities: capabilitiesWith() })).toBe(false)
  })

  it('stays quiet under an automated run', () => {
    expect(shouldShowFunctionKeysNudge({ ...ready, automatedRun: true })).toBe(false)
  })
})

describe('offerStandardFunctionKeys', () => {
  it('stamps the ledger as the toast goes up, records the offer, and raises a persistent toast', () => {
    offerStandardFunctionKeys()

    expect(mocks.setSetting).toHaveBeenCalledWith(
      'behavior.functionKeysNudgeOfferedAt',
      expect.stringMatching(/^\d{4}-\d{2}-\d{2}T/),
    )
    expect(mocks.trackEvent).toHaveBeenCalledWith('function_keys_offered')
    expect(mocks.addToast).toHaveBeenCalledOnce()
    expect(mocks.addToast.mock.calls[0][1]).toMatchObject({
      level: 'info',
      dismissal: 'persistent',
      id: FUNCTION_KEYS_NUDGE_TOAST_ID,
    })
  })

  it('counts the toast frame X as a dismissal, distinct from an active no', () => {
    offerStandardFunctionKeys()

    const options = mocks.addToast.mock.calls[0][1] as { onDismiss?: () => void }
    options.onDismiss?.()

    expect(mocks.trackEvent).toHaveBeenCalledWith('function_keys_answered', { answer: 'dismissed' })
    expect(mocks.setSetting).not.toHaveBeenCalledWith('keyboard.standardFunctionKeys', expect.anything())
  })
})

describe('answering', () => {
  it('a yes turns the setting on and says so', () => {
    acceptFunctionKeys('function-keys-nudge')

    expect(mocks.dismissToast).toHaveBeenCalledWith('function-keys-nudge')
    expect(mocks.trackEvent).toHaveBeenCalledWith('function_keys_answered', { answer: 'yes' })
    expect(mocks.setSetting).toHaveBeenCalledWith('keyboard.standardFunctionKeys', true)
    expect(mocks.addToast).toHaveBeenCalledWith('main.functionKeysNudge.accepted', { level: 'success' })
  })

  it('a no leaves the setting alone', () => {
    declineFunctionKeys('function-keys-nudge')

    expect(mocks.dismissToast).toHaveBeenCalledWith('function-keys-nudge')
    expect(mocks.trackEvent).toHaveBeenCalledWith('function_keys_answered', { answer: 'no' })
    expect(mocks.setSetting).not.toHaveBeenCalled()
  })
})
