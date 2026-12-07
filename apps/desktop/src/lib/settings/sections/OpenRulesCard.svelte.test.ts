/**
 * Tier-3 tests for `OpenRulesCard.svelte` and its inline `OpenRuleEditor.svelte`, the
 * "Apps for file types" card in Behavior › Opening files.
 *
 * The rules live in the backend, so what's pinned here is the list → rendering map
 * (rows, the empty state, a missing app), that every write renders what the backend
 * answered, the add, edit, and remove flows with their focus moves, a refusal worded
 * inline, and that a change made elsewhere (the context menu) lands live.
 *
 * The IPC wrappers are mocked; their typed refusal class stays real, so the editor's
 * `asOpenRuleRefusal` reads it back the way it will in the app.
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import { withCapabilities } from '#lib/platform/test-platform.js'
import type { OpenRule, OpenRuleAppChoice, OpenRuleView, RuleApp } from '#lib/tauri-commands/index.js'

const ipc = vi.hoisted(() => ({
  openRulesList: vi.fn(),
  openRulesSave: vi.fn(),
  openRulesRemove: vi.fn(),
  openRulesAppsForExtensions: vi.fn(),
  openRulesPickApp: vi.fn(),
  onOpenRulesChanged: vi.fn(),
}))
vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  ...ipc,
}))

const enter = vi.hoisted(() => {
  const behavior: Record<string, string> = {}
  return { behavior }
})
vi.mock('#lib/open-rules/enter-browses.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  liveEnterBehavior: () => enter.behavior,
}))
const keys = vi.hoisted(() => ({ hasOpenInAppKey: true }))
vi.mock('#lib/shortcuts/reactive-shortcuts.svelte.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  commandHasShortcut: (id: string) => (id === 'nav.openInDefaultApp' ? keys.hasOpenInAppKey : true),
}))

// Hoisted: the card's import graph reads the platform while modules load.
vi.hoisted(() => {
  vi.stubGlobal('__CMDR_PLATFORM__', 'macos')
  vi.stubGlobal('__CMDR_CAPABILITIES__', { openWithRules: true })
})

import { OpenRuleRefused } from '#lib/tauri-commands/index.js'
import { clearSearchIndex } from '#lib/settings/settings-search.js'
import OpenRulesCard from './OpenRulesCard.svelte'

const FOOBAR: RuleApp = {
  bundleId: 'com.foobar2000.mac',
  path: '/Applications/foobar2000.app',
  displayName: 'foobar2000',
}
const MUSIC: RuleApp = { bundleId: 'com.apple.Music', path: '/System/Applications/Music.app', displayName: 'Music' }
const VLC: RuleApp = { bundleId: 'org.videolan.vlc', path: '/Applications/VLC.app', displayName: 'VLC' }

function view(extensions: string[], app: RuleApp, found = true): OpenRuleView {
  return {
    rule: { extensions, app },
    resolvedPath: found ? app.path : null,
    icon: found ? 'data:image/webp;base64,AA' : null,
  }
}

const FLAC_RULE = view(['flac', 'ape'], FOOBAR)
const MP3_RULE = view(['mp3'], MUSIC)

let changed: ((rules: OpenRuleView[]) => void) | null = null
let mounted: { target: HTMLElement; instance: ReturnType<typeof mount> } | undefined

async function settle(): Promise<void> {
  for (let i = 0; i < 4; i++) await tick()
}

async function mountCard(searchQuery = ''): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mounted = { target, instance: mount(OpenRulesCard, { target, props: { searchQuery } }) }
  await settle()
  return target
}

function rowTexts(target: HTMLElement): string[] {
  return Array.from(target.querySelectorAll<HTMLElement>('.rule-text')).map((el) =>
    el.textContent.replace(/\s+/g, ' ').trim(),
  )
}

function button(scope: ParentNode, label: string): HTMLButtonElement {
  const found = Array.from(scope.querySelectorAll<HTMLButtonElement>('button')).find(
    (b) => b.textContent.trim() === label,
  )
  if (!found) throw new Error(`no “${label}” button`)
  return found
}

function extensionsField(target: HTMLElement): HTMLInputElement {
  const field = target.querySelector<HTMLInputElement>('.rule-editor input')
  if (!field) throw new Error('no editor open')
  return field
}

function type(field: HTMLInputElement, text: string): void {
  field.value = text
  field.dispatchEvent(new Event('input', { bubbles: true }))
}

async function pickApp(target: HTMLElement, value: string): Promise<void> {
  target.querySelector<HTMLButtonElement>('.rule-editor .select-trigger')?.click()
  await tick()
  Array.from(document.querySelectorAll<HTMLElement>('[data-part="item"]'))
    .find((el) => el.getAttribute('data-value') === value)
    ?.click()
  await settle()
}

function announced(): string {
  return document.querySelector('[data-live-announcer]')?.textContent ?? ''
}

beforeEach(() => {
  vi.clearAllMocks()
  clearSearchIndex()
  withCapabilities('openWithRules')
  changed = null
  enter.behavior = { zip: 'ask', ooxml: 'open' }
  keys.hasOpenInAppKey = true
  ipc.openRulesList.mockResolvedValue([FLAC_RULE, MP3_RULE])
  ipc.openRulesAppsForExtensions.mockResolvedValue([
    { app: MUSIC, icon: null, isDefault: true },
    { app: VLC, icon: null, isDefault: false },
  ] satisfies OpenRuleAppChoice[])
  ipc.openRulesPickApp.mockResolvedValue(null)
  ipc.onOpenRulesChanged.mockImplementation((onChange: (rules: OpenRuleView[]) => void) => {
    changed = onChange
    return Promise.resolve(() => {})
  })
})

afterEach(() => {
  if (mounted) {
    void unmount(mounted.instance)
    mounted.target.remove()
    mounted = undefined
  }
  document.body.innerHTML = ''
})

describe('the rule list', () => {
  it('shows each rule’s app, icon, and extensions, with Edit and Remove', async () => {
    const target = await mountCard()

    expect(rowTexts(target)).toEqual(['foobar2000 .flac, .ape', 'Music .mp3'])
    expect(target.querySelectorAll('.rule-icon img')).toHaveLength(2)
    expect(target.querySelectorAll('.rule-actions button')).toHaveLength(4)
    expect(target.querySelector('.rules-empty')).toBeNull()
    // Each row's buttons say which rule they act on.
    expect(button(target, 'Edit').getAttribute('aria-describedby')).toBe('open-rule-0')
  })

  it('explains what rules do when there are none', async () => {
    ipc.openRulesList.mockResolvedValue([])
    const target = await mountCard()

    expect(target.querySelector('.rules-empty')?.textContent).toBe(
      'No rules yet, so every file opens in its usual app.',
    )
    expect(target.querySelector('.rules-list')).toBeNull()
    expect(button(target, 'Add a rule…')).toBeTruthy()
  })

  it('marks a rule whose app is gone', async () => {
    ipc.openRulesList.mockResolvedValue([view(['flac'], FOOBAR, false)])
    const target = await mountCard()

    expect(target.querySelector('.rule-missing')?.textContent.trim()).toBe('foobar2000 isn’t installed')
    expect(target.querySelector('.rule-icon img')).toBeNull()
  })

  it('follows a change made elsewhere, like the context menu', async () => {
    const target = await mountCard()
    changed?.([MP3_RULE, view(['ogg'], VLC)])
    await settle()

    expect(rowTexts(target)).toEqual(['Music .mp3', 'VLC .ogg'])
  })

  // A rule on a type Enter browses never reaches Enter, so the row says what does open it
  // (#1778): the card's intro alone promised Enter.
  it('says Enter browses inside a rule’s types where it does, and names Open in app’s key', async () => {
    enter.behavior = { zip: 'browse', ooxml: 'open' }
    ipc.openRulesList.mockResolvedValue([view(['zip', 'cbz', '7z'], VLC), MP3_RULE])
    const target = await mountCard()

    const notes = target.querySelectorAll<HTMLElement>('[data-open-rule-enter-note]')
    expect(notes).toHaveLength(1)
    expect(notes[0].textContent.replace(/\s+/g, ' ').trim()).toMatch(
      /^Enter browses inside \.zip, \.7z files\. Press .+ to open them in VLC\.$/,
    )
    expect(notes[0].querySelector('.shortcut-chip, kbd, [data-shortcut-chip]')).not.toBeNull()
  })

  it('names the command where no key runs Open in app', async () => {
    enter.behavior = { zip: 'browse' }
    keys.hasOpenInAppKey = false
    ipc.openRulesList.mockResolvedValue([view(['zip'], VLC)])
    const target = await mountCard()

    expect(target.querySelector('[data-open-rule-enter-note]')?.textContent.trim()).toBe(
      'Enter browses inside .zip files. Use Open in app to open them in VLC.',
    )
  })

  it('says nothing more where Enter opens every type the rule names', async () => {
    ipc.openRulesList.mockResolvedValue([view(['zip'], VLC)])
    const target = await mountCard()

    expect(target.querySelector('[data-open-rule-enter-note]')).toBeNull()
  })

  it('renders nothing where the OS has no rules', async () => {
    withCapabilities()
    const target = await mountCard()

    expect(target.querySelector('section')).toBeNull()
    expect(ipc.openRulesList).not.toHaveBeenCalled()
  })

  it('hides under a search that doesn’t reach it, and shows under one that does', async () => {
    const hidden = await mountCard('zoom')
    expect(hidden.querySelector('section')).toBeNull()
    clearSearchIndex()
    const shown = await mountCard('always open with')
    expect(shown.querySelector('section#settings-open-rules')).not.toBeNull()
  })
})

describe('adding a rule', () => {
  it('saves the typed extensions with the picked app, then shows the backend’s list', async () => {
    const saved = view(['ogg', 'opus'], VLC)
    ipc.openRulesSave.mockResolvedValue([FLAC_RULE, MP3_RULE, saved])
    const target = await mountCard()

    button(target, 'Add a rule…').click()
    await settle()
    const field = extensionsField(target)
    expect(document.activeElement).toBe(field)

    type(field, '.ogg OPUS')
    await vi.waitFor(() => {
      expect(ipc.openRulesAppsForExtensions).toHaveBeenCalledWith(['ogg', 'opus'])
    })
    await settle()
    await pickApp(target, 'org.videolan.vlc')
    button(target, 'Save').click()
    await settle()

    expect(ipc.openRulesSave).toHaveBeenCalledExactlyOnceWith(null, {
      extensions: ['ogg', 'opus'],
      app: VLC,
    } satisfies OpenRule)
    expect(target.querySelector('.rule-editor')).toBeNull()
    expect(rowTexts(target)).toContain('VLC .ogg, .opus')
    await vi.waitFor(() => {
      expect(announced()).toBe('Saved. Files ending in .ogg, .opus now open with VLC.')
    })
    expect(document.activeElement?.textContent.trim()).toBe('Add a rule…')
  })

  it('takes an app from the picker', async () => {
    ipc.openRulesPickApp.mockResolvedValue(FOOBAR)
    ipc.openRulesSave.mockResolvedValue([FLAC_RULE])
    ipc.openRulesList.mockResolvedValue([])
    const target = await mountCard()

    button(target, 'Add a rule…').click()
    await settle()
    type(extensionsField(target), 'flac')
    await pickApp(target, '__choose_rule_app__')
    button(target, 'Save').click()
    await settle()

    expect(ipc.openRulesSave).toHaveBeenCalledExactlyOnceWith(null, { extensions: ['flac'], app: FOOBAR })
  })

  it('asks for an app before saving without one', async () => {
    const target = await mountCard()
    button(target, 'Add a rule…').click()
    await settle()
    type(extensionsField(target), 'flac')
    button(target, 'Save').click()
    await settle()

    expect(ipc.openRulesSave).not.toHaveBeenCalled()
    expect(target.querySelector('.editor-note')?.textContent).toBe('Choose the app these files open with.')
  })

  it('Escape closes the editor and gives focus back to “Add a rule…”', async () => {
    const target = await mountCard()
    button(target, 'Add a rule…').click()
    await settle()
    const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })
    extensionsField(target).dispatchEvent(escape)
    await settle()

    expect(target.querySelector('.rule-editor')).toBeNull()
    expect(document.activeElement?.textContent.trim()).toBe('Add a rule…')
  })
})

describe('editing a rule', () => {
  it('starts from the rule and saves it in place', async () => {
    ipc.openRulesSave.mockResolvedValue([view(['flac'], FOOBAR), MP3_RULE])
    const target = await mountCard()

    button(target, 'Edit').click()
    await settle()
    const field = extensionsField(target)
    expect(field.value).toBe('flac, ape')
    expect(target.querySelector('.rule-editor .select-value')?.textContent.trim()).toBe('foobar2000')

    type(field, 'flac')
    button(target, 'Save').click()
    await settle()

    expect(ipc.openRulesSave).toHaveBeenCalledExactlyOnceWith(0, { extensions: ['flac'], app: FOOBAR })
    expect(rowTexts(target)[0]).toBe('foobar2000 .flac')
    // Focus goes back to the row's own Edit.
    expect(document.activeElement?.closest('[data-edit-index]')?.getAttribute('data-edit-index')).toBe('0')
  })

  it('shows a refusal inline, naming the rule that holds the extension', async () => {
    ipc.openRulesSave.mockRejectedValue(new OpenRuleRefused({ kind: 'extensionTaken', extension: 'mp3', ruleIndex: 1 }))
    const target = await mountCard()

    button(target, 'Edit').click()
    await settle()
    const field = extensionsField(target)
    type(field, 'flac mp3')
    button(target, 'Save').click()
    await settle()

    const note = target.querySelector('.editor-note')
    expect(note?.textContent).toBe('.mp3 already opens with Music in another rule. Take it out of that rule first.')
    expect(note?.getAttribute('role')).toBe('alert')
    expect(field.getAttribute('aria-invalid')).toBe('true')
    expect(field.getAttribute('aria-describedby')).toContain(note?.id ?? 'missing')
    // Nothing was written, so the editor stays open with what was typed.
    expect(field.value).toBe('flac mp3')

    // Fixing the extensions answers the note.
    type(field, 'flac')
    await settle()
    expect(target.querySelector('.editor-note')).toBeNull()
    expect(field.getAttribute('aria-invalid')).not.toBe('true')
  })
})

describe('a change from elsewhere while editing', () => {
  it('keeps the editor and what’s typed when the rule is still there', async () => {
    const target = await mountCard()
    button(target, 'Edit').click()
    await settle()
    type(extensionsField(target), 'flac wv')
    changed?.([FLAC_RULE, MP3_RULE, view(['ogg'], VLC)])
    await settle()

    expect(extensionsField(target).value).toBe('flac wv')
  })

  // The context menu's "Cmdr rule for .flac files → VLC" empties and drops the rule above, so the
  // edited rule slides up a slot. The save must land on that rule, never on whatever now sits
  // in the slot the editor opened on (here VLC's new rule).
  it('saves the edited rule where it now sits when a rule above it went', async () => {
    const flacOnly = view(['flac'], FOOBAR)
    const flacToVlc = view(['flac'], VLC)
    ipc.openRulesList.mockResolvedValue([flacOnly, MP3_RULE])
    ipc.openRulesSave.mockResolvedValue([view(['mp3', 'm4a'], MUSIC), flacToVlc])
    const target = await mountCard()
    const edits = target.querySelectorAll<HTMLButtonElement>('[data-edit-index] button')
    edits[2].click() // the mp3 rule's Edit
    await settle()
    type(extensionsField(target), 'mp3 m4a')

    changed?.([MP3_RULE, flacToVlc])
    await settle()
    button(target, 'Save').click()
    await settle()

    expect(ipc.openRulesSave).toHaveBeenCalledExactlyOnceWith(0, { extensions: ['mp3', 'm4a'], app: MUSIC })
    expect(document.activeElement?.closest('[data-edit-index]')?.getAttribute('data-edit-index')).toBe('0')
  })

  it('refuses to save over a rule that changed elsewhere, and keeps what’s typed', async () => {
    const target = await mountCard()
    button(target, 'Edit').click()
    await settle()
    type(extensionsField(target), 'flac ape wv')

    // The menu added .alac to this very rule; saving the editor's list would drop it.
    changed?.([view(['flac', 'ape', 'alac'], FOOBAR), MP3_RULE])
    await settle()
    button(target, 'Save').click()
    await settle()

    expect(ipc.openRulesSave).not.toHaveBeenCalled()
    expect(target.querySelector('.editor-note')?.textContent).toBe(
      'The rules changed while you were editing. Check the list, then save again.',
    )
    expect(extensionsField(target).value).toBe('flac ape wv')
  })

  it('closes the editor when the rule being edited is gone', async () => {
    const target = await mountCard()
    const edits = target.querySelectorAll<HTMLButtonElement>('[data-edit-index] button')
    edits[2].click() // the second rule's Edit (each row has Edit, then Remove)
    await settle()
    expect(target.querySelector('.rule-editor')).not.toBeNull()

    changed?.([FLAC_RULE])
    await settle()

    expect(target.querySelector('.rule-editor')).toBeNull()
    expect(button(target, 'Add a rule…').disabled).toBe(false)
  })
})

describe('removing a rule', () => {
  it('removes it, shows the backend’s list, says so, and lands on the next rule’s Edit', async () => {
    ipc.openRulesRemove.mockResolvedValue([MP3_RULE])
    const target = await mountCard()

    button(target, 'Remove').click()
    await settle()

    expect(ipc.openRulesRemove).toHaveBeenCalledExactlyOnceWith(0)
    expect(rowTexts(target)).toEqual(['Music .mp3'])
    await vi.waitFor(() => {
      expect(announced()).toBe('Removed the rule for .flac, .ape.')
    })
    expect(document.activeElement?.textContent.trim()).toBe('Edit')
  })
})
