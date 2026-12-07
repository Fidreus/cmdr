/**
 * Tier-3 a11y audit for `OpenRuleEnterNote.svelte`, the line under an open-with rule whose
 * types Enter browses inside, with its key chip and without one.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { mount, tick } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

const m = vi.hoisted(() => ({ hasKey: true }))
vi.mock('#lib/open-rules/enter-browses.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  liveEnterBehavior: () => ({ zip: 'browse', ooxml: 'open' }),
}))
vi.mock('#lib/shortcuts/reactive-shortcuts.svelte.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  commandHasShortcut: () => m.hasKey,
}))

import OpenRuleEnterNote from './OpenRuleEnterNote.svelte'

async function mountNote(extensions: string[]): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(OpenRuleEnterNote, { target, props: { extensions, appName: 'Archiver' } })
  await tick()
  return target
}

beforeEach(() => {
  m.hasKey = true
  document.body.innerHTML = ''
})

describe('OpenRuleEnterNote', () => {
  it('has no a11y violations with the key chip', async () => {
    const target = await mountNote(['zip'])
    expect(target.querySelector('[data-open-rule-enter-note]')).not.toBeNull()
    await expectNoA11yViolations(target)
  })

  it('has no a11y violations naming the command, with no key', async () => {
    m.hasKey = false
    const target = await mountNote(['zip'])
    expect(target.textContent.trim()).toBe('Enter browses inside .zip files. Use Open in app to open them in Archiver.')
    await expectNoA11yViolations(target)
  })

  it('renders nothing where Enter opens every type', async () => {
    const target = await mountNote(['flac'])
    expect(target.querySelector('[data-open-rule-enter-note]')).toBeNull()
  })
})
