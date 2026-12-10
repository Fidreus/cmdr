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

const enter = vi.hoisted(() => ({
  browses: vi.fn<(extension: string) => boolean>(),
  openKey: vi.fn<() => string | undefined>(),
}))
vi.mock('./enter-browses', () => ({ enterBrowsesExtension: enter.browses, openInAppShortcut: enter.openKey }))

import { OPEN_RULE_SET_TOAST_ID, ruleSetMessage, startOpenRuleSetBridge } from './rule-set-bridge'

const ENTER_OPENS = { enterBrowses: false, openKey: '⇧⏎' }

describe('the "Always open with" toast', () => {
  beforeEach(() => {
    addToast.mockClear()
    enter.browses.mockReturnValue(false)
    enter.openKey.mockReturnValue('⇧⏎')
  })

  it('says which app opens the extension from now on', () => {
    expect(ruleSetMessage({ extension: 'flac', appName: 'foobar2000' }, ENTER_OPENS)).toBe(
      'From now on, Cmdr opens .flac files with foobar2000.',
    )
  })

  it('says the usual app is back when the rule was stopped', () => {
    expect(ruleSetMessage({ extension: 'flac', appName: null }, ENTER_OPENS)).toBe(
      'Cmdr opens .flac files in their usual app again.',
    )
  })

  // On a type whose Enter browses, "Cmdr opens .zip files with X" promised Enter, which kept
  // browsing (#1778): the toast names the key that does open them.
  it('names the Open in app key, not Enter, on a type whose Enter browses', () => {
    expect(ruleSetMessage({ extension: 'zip', appName: 'Archiver' }, { enterBrowses: true, openKey: '⇧⏎' })).toBe(
      'From now on, Cmdr opens .zip files with Archiver when you press ⇧⏎. Enter still browses inside them.',
    )
  })

  it('names the command once no key runs it', () => {
    expect(ruleSetMessage({ extension: 'zip', appName: 'Archiver' }, { enterBrowses: true, openKey: undefined })).toBe(
      'From now on, Open in app opens .zip files with Archiver. Enter still browses inside them.',
    )
  })

  it('reads the live Enter setting and key when the menu sets a rule', async () => {
    enter.browses.mockReturnValue(true)
    enter.openKey.mockReturnValue('⌥O')
    await startOpenRuleSetBridge()
    emit({ extension: 'cbz', appName: 'Comic Reader' })

    expect(enter.browses).toHaveBeenCalledWith('cbz')
    const [, options] = addToast.mock.calls[0] as [unknown, { props: { message: string } }]
    expect(options.props.message).toContain('when you press ⌥O')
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
