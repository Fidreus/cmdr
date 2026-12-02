/**
 * Tier 3 a11y for the Servers list's "networking is off" line: its Settings link sits inline
 * in a sentence, where an underline is the only visual cue, so it's worth auditing.
 */
import { describe, it, vi, beforeEach } from 'vitest'
import { mount, tick } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import NetworkOffNote from './NetworkOffNote.svelte'

vi.mock('#lib/settings/reactive-settings.svelte.js', () => ({ getNetworkEnabled: () => false }))
vi.mock('#lib/settings/settings-window.js', () => ({
  openSettingsWindow: vi.fn(() => Promise.resolve()),
  settingAnchorId: (id: string) => `setting-${id}`,
}))

describe('NetworkOffNote a11y', () => {
  beforeEach(() => {
    document.body.innerHTML = ''
  })

  it('has no a11y violations', async () => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    mount(NetworkOffNote, { target, props: { kind: 'network' } })
    await tick()
    await expectNoA11yViolations(target)
  })
})
