/**
 * Tier-3 a11y audit for the "Apps for file types" card (`OpenRulesCard.svelte`) and its inline
 * editor (`OpenRuleEditor.svelte`), one case per state a person can reach: rules (all three
 * apps, one of them gone), no rules, the editor adding, and the editor showing each kind of
 * refusal. jsdom has no colors; the `a11y-contrast` check covers those in light and dark.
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
import OpenRuleSummary from './OpenRuleSummary.svelte'

const FOOBAR: RuleApp = {
  bundleId: 'com.foobar2000.mac',
  path: '/Applications/foobar2000.app',
  displayName: 'foobar2000',
}
const MUSIC: RuleApp = { bundleId: 'com.apple.Music', path: '/System/Applications/Music.app', displayName: 'Music' }
const MUSIC_PLACE = { resolvedPath: MUSIC.path, icon: 'data:image/webp;base64,AA' }

const RULES: OpenRuleView[] = [
  {
    rule: { extensions: ['flac', 'ape'], open: MUSIC, view: FOOBAR, edit: MUSIC },
    open: MUSIC_PLACE,
    view: { resolvedPath: null, icon: null },
    edit: MUSIC_PLACE,
  },
  { rule: { extensions: ['mp3'], open: MUSIC, view: null, edit: null }, open: MUSIC_PLACE, view: null, edit: null },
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

describe('OpenRuleSummary a11y', () => {
  it('with three apps, one gone, has no violations', async () => {
    const target = await mountInto(OpenRuleSummary, { view: RULES[0], id: 'open-rule-0' })
    await expectNoA11yViolations(target)
  })
})

describe('OpenRuleEditor a11y', () => {
  it.each([
    { about: 'the extensions', refusal: { kind: 'extensionTaken', extension: 'mp3', ruleIndex: 1 } as const },
    { about: 'the apps', refusal: { kind: 'noApp' } as const },
  ])('editing a rule, showing a refusal about $about, has no violations', async ({ refusal }) => {
    ipc.openRulesSave.mockRejectedValue(new OpenRuleRefused(refusal))
    const target = await mountInto(OpenRuleEditor, {
      index: 0,
      initialView: RULES[0],
      rules: RULES,
      onSaved: () => {},
      onCancel: () => {},
    })
    target.querySelector<HTMLFormElement>('form')?.requestSubmit()
    await settle()
    await expectNoA11yViolations(target)
  })
})
