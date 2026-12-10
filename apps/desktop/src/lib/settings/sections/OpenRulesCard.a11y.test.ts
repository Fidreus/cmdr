/**
 * Tier-3 a11y audit for the "Apps for file types" card (`OpenRulesCard.svelte`) and its inline
 * editor (`OpenRuleEditor.svelte`), one case per state a person can reach: rules
 * (one with its app gone), no rules, the editor adding, and the editor showing a refusal.
 */

import { describe, it, vi, beforeEach, afterEach } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import { withCapabilities } from '#lib/platform/test-platform.js'
import type { OpenRuleView, RuleApp } from '#lib/tauri-commands/index.js'

const ipc = vi.hoisted(() => ({
  openRulesList: vi.fn(),
  openRulesSave: vi.fn(),
  openRulesRemove: vi.fn(),
  openRulesAppsForExtensions: vi.fn(() => Promise.resolve([])),
  openRulesPickApp: vi.fn(() => Promise.resolve(null)),
  onOpenRulesChanged: vi.fn(() => Promise.resolve(() => {})),
}))
vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  ...ipc,
}))

vi.hoisted(() => {
  vi.stubGlobal('__CMDR_PLATFORM__', 'macos')
  vi.stubGlobal('__CMDR_CAPABILITIES__', { openWithRules: true })
})

import { OpenRuleRefused } from '#lib/tauri-commands/index.js'
import OpenRulesCard from './OpenRulesCard.svelte'
import OpenRuleEditor from './OpenRuleEditor.svelte'

const FOOBAR: RuleApp = {
  bundleId: 'com.foobar2000.mac',
  path: '/Applications/foobar2000.app',
  displayName: 'foobar2000',
}
const MUSIC: RuleApp = { bundleId: 'com.apple.Music', path: '/System/Applications/Music.app', displayName: 'Music' }

const RULES: OpenRuleView[] = [
  { rule: { extensions: ['flac', 'ape'], app: FOOBAR }, resolvedPath: null, icon: null },
  { rule: { extensions: ['mp3'], app: MUSIC }, resolvedPath: MUSIC.path, icon: 'data:image/webp;base64,AA' },
]

let cleanup: (() => void) | undefined

async function settle(): Promise<void> {
  for (let i = 0; i < 4; i++) await tick()
}

async function mountInto<P extends Record<string, unknown>>(
  component: Parameters<typeof mount<P, Record<string, never>>>[0],
  props: P,
): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  const instance = mount(component, { target, props })
  cleanup = () => {
    void unmount(instance)
    target.remove()
  }
  await settle()
  return target
}

beforeEach(() => {
  vi.clearAllMocks()
  withCapabilities('openWithRules')
  ipc.openRulesList.mockResolvedValue(RULES)
})

afterEach(() => {
  cleanup?.()
  cleanup = undefined
})

describe('OpenRulesCard a11y', () => {
  it('with rules, one of them missing its app, has no violations', async () => {
    const target = await mountInto(OpenRulesCard, { searchQuery: '' })
    await expectNoA11yViolations(target)
  })

  it('with no rules has no violations', async () => {
    ipc.openRulesList.mockResolvedValue([])
    const target = await mountInto(OpenRulesCard, { searchQuery: '' })
    await expectNoA11yViolations(target)
  })

  it('while adding a rule has no violations', async () => {
    const target = await mountInto(OpenRulesCard, { searchQuery: '' })
    Array.from(target.querySelectorAll('button'))
      .find((b) => b.textContent.trim() === 'Add a rule…')
      ?.click()
    await settle()
    await expectNoA11yViolations(target)
  })
})

describe('OpenRuleEditor a11y', () => {
  it('editing a rule, showing a refusal, has no violations', async () => {
    ipc.openRulesSave.mockRejectedValue(new OpenRuleRefused({ kind: 'extensionTaken', extension: 'mp3', ruleIndex: 1 }))
    const target = await mountInto(OpenRuleEditor, {
      index: 0,
      initialRule: RULES[0].rule,
      rules: RULES,
      onSaved: () => {},
      onCancel: () => {},
    })
    target.querySelector<HTMLFormElement>('form')?.requestSubmit()
    await settle()
    await expectNoA11yViolations(target)
  })
})
