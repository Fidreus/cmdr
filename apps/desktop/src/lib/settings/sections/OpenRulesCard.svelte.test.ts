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
import type { OpenRule, OpenRuleAppChoice, OpenRuleView, RuleApp, RuleRole } from '#lib/tauri-commands/index.js'
import type { RuleAppPlace } from '#lib/ipc/bindings.js'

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
const keys = vi.hoisted(() => ({ hasOpenInAppKey: true, live: {} as Record<string, string[]> }))
vi.mock('#lib/shortcuts/reactive-shortcuts.svelte.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  commandHasShortcut: (id: string) => (id === 'nav.openInDefaultApp' ? keys.hasOpenInAppKey : true),
  getLiveShortcutsReactive: (id: string) => keys.live[id] ?? [],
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

type RoleApps = Partial<Record<RuleRole, RuleApp>>

/** A rule with these apps, all of them on this Mac except the ones in `gone`. */
function viewOf(
  extensions: string[],
  { open = null, view = null, edit = null }: RoleApps | OpenRule,
  gone: RuleApp[] = [],
): OpenRuleView {
  const place = (app: RuleApp | null): RuleAppPlace | null => {
    if (app === null) return null
    return gone.includes(app)
      ? { resolvedPath: null, icon: null }
      : { resolvedPath: app.path, icon: 'data:image/webp;base64,AA' }
  }
  return { rule: { extensions, open, view, edit }, open: place(open), view: place(view), edit: place(edit) }
}

/** A rule that only names an Open app. */
function view(extensions: string[], app: RuleApp): OpenRuleView {
  return viewOf(extensions, { open: app })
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
  return Array.from(target.querySelectorAll<HTMLElement>('.rule-summary')).map((el) =>
    el.textContent
      .replace(/\s*·\s*/g, ' · ')
      .replace(/\s+/g, ' ')
      .trim(),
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

const CHOOSER_LABELS: Record<RuleRole, string> = { open: 'Open', view: 'View', edit: 'Edit' }

function chooser(target: HTMLElement, role: RuleRole): HTMLButtonElement {
  const trigger = target.querySelector<HTMLButtonElement>(
    `.rule-editor .select-trigger[aria-label="${CHOOSER_LABELS[role]}"]`,
  )
  if (!trigger) throw new Error(`no ${role} chooser`)
  return trigger
}

/** What each chooser shows, Open, View, Edit. */
function chosen(target: HTMLElement): string[] {
  return (['open', 'view', 'edit'] as const).map((role) => chooser(target, role).textContent.trim())
}

async function pickApp(target: HTMLElement, { role, value }: { role: RuleRole; value: string }): Promise<void> {
  const trigger = chooser(target, role)
  trigger.click()
  await tick()
  Array.from(
    document
      .getElementById(trigger.getAttribute('aria-controls') ?? '')
      ?.querySelectorAll<HTMLElement>('[data-part="item"]') ?? [],
  )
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
  keys.live = { 'nav.openInDefaultApp': ['⇧⏎'], 'nav.open': ['⏎'], 'file.viewInApp': ['⌥F3'], 'file.edit': ['F4'] }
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
  it('shows each rule’s extensions, then its app and icon, with Edit and Remove', async () => {
    const target = await mountCard()

    expect(rowTexts(target)).toEqual(['.flac, .ape Open: foobar2000', '.mp3 Open: Music'])
    expect(target.querySelectorAll('.rule-app-icon img')).toHaveLength(2)
    expect(target.querySelectorAll('.rule-actions button')).toHaveLength(4)
    expect(target.querySelector('.rules-empty')).toBeNull()
    // Each row's buttons say which rule they act on.
    expect(button(target, 'Edit').getAttribute('aria-describedby')).toBe('open-rule-0')
  })

  it('names only the apps a rule has, in the order Open, View, Edit', async () => {
    ipc.openRulesList.mockResolvedValue([
      viewOf(['flac'], { edit: FOOBAR, view: VLC, open: MUSIC }),
      viewOf(['epub'], { view: VLC }),
      viewOf(['md'], { open: MUSIC, edit: VLC }),
    ])
    const target = await mountCard()

    expect(rowTexts(target)).toEqual([
      '.flac Open: Music · View: VLC · Edit: foobar2000',
      '.epub View: VLC',
      '.md Open: Music · Edit: VLC',
    ])
  })

  it('explains what rules do when there are none', async () => {
    ipc.openRulesList.mockResolvedValue([])
    const target = await mountCard()

    expect(target.querySelector('.rules-empty')?.textContent).toBe('No rules yet, so every file uses your usual apps.')
    expect(target.querySelector('.rules-list')).toBeNull()
    expect(button(target, 'Add a rule…')).toBeTruthy()
  })

  it('marks each app that’s gone, once, and keeps its name with a plain icon', async () => {
    ipc.openRulesList.mockResolvedValue([
      viewOf(['flac'], { open: FOOBAR, view: FOOBAR, edit: VLC }, [FOOBAR, VLC]),
      viewOf(['mp3'], { open: MUSIC, view: VLC }, [VLC]),
    ])
    const target = await mountCard()

    const [both, one] = Array.from(target.querySelectorAll<HTMLElement>('.rule-summary'))
    const missing = (row: HTMLElement): string[] =>
      Array.from(row.querySelectorAll('.rule-missing')).map((el) => el.textContent.trim())
    expect(missing(both)).toEqual(['foobar2000 isn’t installed', 'VLC isn’t installed'])
    expect(both.querySelector('.rule-app-icon img')).toBeNull()
    expect(missing(one)).toEqual(['VLC isn’t installed'])
    expect(one.querySelectorAll('.rule-app-icon img')).toHaveLength(1)
  })

  it('follows a change made elsewhere, like the context menu', async () => {
    const target = await mountCard()
    changed?.([MP3_RULE, view(['ogg'], VLC)])
    await settle()

    expect(rowTexts(target)).toEqual(['.mp3 Open: Music', '.ogg Open: VLC'])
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

  it('says nothing about Enter for a rule with no Open app', async () => {
    enter.behavior = { zip: 'browse' }
    ipc.openRulesList.mockResolvedValue([viewOf(['zip'], { view: VLC, edit: MUSIC })])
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
    const byRole = await mountCard('view in app')
    expect(byRole.querySelector('section#settings-open-rules')).not.toBeNull()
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
    expect(chosen(target)).toEqual(['Default app', 'Same as Open', 'The app in “Edit files in”'])
    await pickApp(target, { role: 'open', value: 'org.videolan.vlc' })
    button(target, 'Save').click()
    await settle()

    expect(ipc.openRulesSave).toHaveBeenCalledExactlyOnceWith(null, {
      extensions: ['ogg', 'opus'],
      open: VLC,
      view: null,
      edit: null,
    } satisfies OpenRule)
    expect(target.querySelector('.rule-editor')).toBeNull()
    expect(rowTexts(target)).toContain('.ogg, .opus Open: VLC')
    await vi.waitFor(() => {
      expect(announced()).toBe('Saved the rule for .ogg, .opus.')
    })
    expect(document.activeElement?.textContent.trim()).toBe('Add a rule…')
  })

  it('saves a rule with only a View app, and leaves the other two alone', async () => {
    ipc.openRulesSave.mockResolvedValue([FLAC_RULE, MP3_RULE, viewOf(['ogg'], { view: VLC })])
    const target = await mountCard()
    button(target, 'Add a rule…').click()
    await settle()
    type(extensionsField(target), 'ogg')
    await vi.waitFor(() => {
      expect(ipc.openRulesAppsForExtensions).toHaveBeenCalledWith(['ogg'])
    })
    await settle()
    await pickApp(target, { role: 'view', value: 'org.videolan.vlc' })

    expect(chosen(target)).toEqual(['Default app', 'VLC', 'The app in “Edit files in”'])
    button(target, 'Save').click()
    await settle()
    expect(ipc.openRulesSave).toHaveBeenCalledExactlyOnceWith(null, {
      extensions: ['ogg'],
      open: null,
      view: VLC,
      edit: null,
    })
  })

  it('shows each chooser’s key, and none where the command has none', async () => {
    keys.live = { 'nav.open': ['⏎'], 'file.edit': ['F4'] }
    const target = await mountCard()
    button(target, 'Add a rule…').click()
    await settle()

    const labels = Array.from(target.querySelectorAll('.chooser-label')).map((el) =>
      el.textContent.replace(/\s+/g, ' ').trim(),
    )
    expect(labels).toEqual(['Open ⏎', 'View', 'Edit F4'])
    // A click must not take the half-filled form away to the shortcut settings.
    expect(target.querySelector('.chooser-label button')).toBeNull()
  })

  it('takes an app from the picker', async () => {
    ipc.openRulesPickApp.mockResolvedValue(FOOBAR)
    ipc.openRulesSave.mockResolvedValue([FLAC_RULE])
    ipc.openRulesList.mockResolvedValue([])
    const target = await mountCard()

    button(target, 'Add a rule…').click()
    await settle()
    type(extensionsField(target), 'flac')
    await pickApp(target, { role: 'edit', value: '__choose_rule_app__' })
    button(target, 'Save').click()
    await settle()

    expect(ipc.openRulesSave).toHaveBeenCalledExactlyOnceWith(null, {
      extensions: ['flac'],
      open: null,
      view: null,
      edit: FOOBAR,
    })
  })

  it('asks for an app when the rule has none, on the first chooser, until one is picked', async () => {
    ipc.openRulesSave.mockRejectedValue(new OpenRuleRefused({ kind: 'noApp' }))
    const target = await mountCard()
    button(target, 'Add a rule…').click()
    await settle()
    type(extensionsField(target), 'flac')
    button(target, 'Save').click()
    await settle()

    const note = target.querySelector('.editor-note')
    expect(note?.textContent).toBe('Choose an app for Open, View, or Edit.')
    expect(note?.getAttribute('role')).toBe('alert')
    expect(document.activeElement).toBe(chooser(target, 'open'))
    expect(chooser(target, 'edit').getAttribute('aria-describedby')).toBe(note?.id)
    expect(extensionsField(target).getAttribute('aria-invalid')).not.toBe('true')

    await vi.waitFor(() => {
      expect(ipc.openRulesAppsForExtensions).toHaveBeenCalledWith(['flac'])
    })
    await settle()
    await pickApp(target, { role: 'view', value: 'org.videolan.vlc' })
    expect(target.querySelector('.editor-note')).toBeNull()
  })

  it('scrolls the whole form into view as it opens, and again when a save is refused', async () => {
    const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => undefined)
    ipc.openRulesSave.mockRejectedValue(new OpenRuleRefused({ kind: 'noApp' }))
    const target = await mountCard()
    button(target, 'Add a rule…').click()
    await settle()
    const form = target.querySelector('.rule-editor')
    expect(form).not.toBeNull()
    expect(scrollIntoView.mock.contexts).toEqual([form])

    button(target, 'Save').click()
    await settle()
    expect(target.querySelector('.editor-note')).not.toBeNull()
    expect(scrollIntoView.mock.contexts).toEqual([form, form])
    scrollIntoView.mockRestore()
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
    expect(chosen(target)).toEqual(['foobar2000', 'Same as Open', 'The app in “Edit files in”'])
    // The rule's own app keeps the icon its row had, though the candidates don't list it.
    expect(chooser(target, 'open').querySelector('img')).not.toBeNull()

    type(field, 'flac')
    button(target, 'Save').click()
    await settle()

    expect(ipc.openRulesSave).toHaveBeenCalledExactlyOnceWith(0, {
      extensions: ['flac'],
      open: FOOBAR,
      view: null,
      edit: null,
    })
    expect(rowTexts(target)[0]).toBe('.flac Open: foobar2000')
    // Focus goes back to the row's own Edit.
    expect(document.activeElement?.closest('[data-edit-index]')?.getAttribute('data-edit-index')).toBe('0')
  })

  it('starts from all three apps, and the first row takes one out', async () => {
    ipc.openRulesList.mockResolvedValue([viewOf(['flac'], { open: MUSIC, view: VLC, edit: FOOBAR })])
    ipc.openRulesSave.mockResolvedValue([viewOf(['flac'], { open: MUSIC, edit: FOOBAR })])
    const target = await mountCard()
    button(target, 'Edit').click()
    await settle()
    expect(chosen(target)).toEqual(['Music', 'VLC', 'foobar2000'])

    await pickApp(target, { role: 'view', value: '__no_rule_app__' })
    expect(chosen(target)).toEqual(['Music', 'Same as Open', 'foobar2000'])
    button(target, 'Save').click()
    await settle()

    expect(ipc.openRulesSave).toHaveBeenCalledExactlyOnceWith(0, {
      extensions: ['flac'],
      open: MUSIC,
      view: null,
      edit: FOOBAR,
    })
  })

  it('shows a refusal inline, naming the extension another rule holds', async () => {
    ipc.openRulesSave.mockRejectedValue(new OpenRuleRefused({ kind: 'extensionTaken', extension: 'mp3', ruleIndex: 1 }))
    const target = await mountCard()

    button(target, 'Edit').click()
    await settle()
    const field = extensionsField(target)
    type(field, 'flac mp3')
    button(target, 'Save').click()
    await settle()

    const note = target.querySelector('.editor-note')
    expect(note?.textContent).toBe('.mp3 is already in another rule. Take it out of that rule first.')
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

    expect(ipc.openRulesSave).toHaveBeenCalledExactlyOnceWith(0, {
      extensions: ['mp3', 'm4a'],
      open: MUSIC,
      view: null,
      edit: null,
    })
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
    expect(rowTexts(target)).toEqual(['.mp3 Open: Music'])
    await vi.waitFor(() => {
      expect(announced()).toBe('Removed the rule for .flac, .ape.')
    })
    expect(document.activeElement?.textContent.trim()).toBe('Edit')
  })
})
