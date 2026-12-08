/**
 * The toast after the menu's "Cmdr rule for .ext files": what it says for a saved rule and for a
 * stopped one, and that it reaches the rules in Settings.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { OpenRuleSetByMenu } from '#lib/ipc/bindings.js'

const addToast = vi.hoisted(() => vi.fn())
vi.mock('#lib/ui/toast/index.js', () => ({ addToast, dismissToast: vi.fn() }))

let emit: (payload: OpenRuleSetByMenu) => void
vi.mock('#lib/tauri-commands/index.js', () => ({
  onOpenRuleSetByMenu: (handler: (payload: OpenRuleSetByMenu) => void) => {
    emit = handler
    return Promise.resolve(vi.fn())
  },
}))

import { OPEN_RULE_SET_TOAST_ID, ruleSetMessage, startOpenRuleSetBridge } from './rule-set-bridge'

describe('the "Always open with" toast', () => {
  beforeEach(() => {
    addToast.mockClear()
  })

  it('says which app opens the extension from now on', () => {
    expect(ruleSetMessage({ extension: 'flac', appName: 'foobar2000' })).toBe(
      'From now on, Cmdr opens .flac files with foobar2000.',
    )
  })

  it('says the usual app is back when the rule was stopped', () => {
    expect(ruleSetMessage({ extension: 'flac', appName: null })).toBe(
      'Cmdr opens .flac files in their usual app again.',
    )
  })

  it('raises one replaceable toast with the sentence', async () => {
    await startOpenRuleSetBridge()
    emit({ extension: 'flac', appName: 'foobar2000' })

    expect(addToast).toHaveBeenCalledOnce()
    const [, options] = addToast.mock.calls[0] as [unknown, { id: string; props: { message: string } }]
    expect(options.id).toBe(OPEN_RULE_SET_TOAST_ID)
    expect(options.props.message).toBe('From now on, Cmdr opens .flac files with foobar2000.')
  })
})
