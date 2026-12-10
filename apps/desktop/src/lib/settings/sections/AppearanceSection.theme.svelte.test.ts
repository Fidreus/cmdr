/**
 * The theme half of Settings > Appearance: the Theme row (disabled below Safari 16.4, with a
 * note), and the rows a theme locks. A theme that sets `accent` locks App color and a forcing
 * `appearance` locks Light / Dark / System, each with "Set by your theme" as the control's
 * description; a managed policy's own note wins over it.
 *
 * The theme module's answers are stubbed (`useThemeAnswers`), so each case sets exactly what the
 * section reads.
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import type { ActiveTheme } from '#lib/ipc/bindings.js'
import AppearanceSection from './AppearanceSection.svelte'

const state = vi.hoisted(() => ({
  colorMix: true,
  locked: new Set<string>(),
  accent: null as { kind: 'color'; hex: string } | { kind: 'system' } | null,
  forcedAppearance: null as 'light' | 'dark' | null,
  theme: null as ActiveTheme | null,
}))

vi.mock('#lib/utils/webkit-compat.js', () => ({
  get hasColorMix() {
    return state.colorMix
  },
}))

vi.mock('#lib/managed-policy/managed-policy.svelte.js', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  isSettingLocked: (id: string) => state.locked.has(id),
}))

vi.mock('#lib/theme/theme-state.svelte.js', () => ({
  useThemeAnswers: () => ({
    get theme() {
      return state.theme
    },
    get accent() {
      return state.accent
    },
    get forcedAppearance() {
      return state.forcedAppearance
    },
    notes: [],
  }),
}))

vi.mock('#lib/settings/settings-store.js', () => ({
  getSetting: vi.fn((key: string) => {
    if (key === 'theme.mode') return 'system'
    if (key === 'theme.active') return 'cmdr'
    if (key === 'appearance.appColor') return 'cmdr-gold'
    if (key === 'appearance.sizeColors') return 'rainbow'
    if (key === 'appearance.dateColors') return 'app'
    if (key === 'appearance.dateTimeFormat') return 'iso'
    if (key === 'appearance.customDateTimeFormat') return 'YYYY-MM-DD HH:mm'
    if (key === 'listing.stripedRows') return false
    return 'none'
  }),
  setSetting: vi.fn(),
  resetSetting: vi.fn(),
  isModified: vi.fn(() => false),
  onSpecificSettingChange: vi.fn(() => () => {}),
  onSettingChange: vi.fn(() => () => {}),
}))

vi.mock('#lib/tauri-commands/index.js', () => ({
  openAppearanceSettings: vi.fn(() => Promise.resolve()),
  listThemes: vi.fn(() =>
    Promise.resolve({
      entries: [
        {
          value: 'cmdr',
          source: 'house',
          name: null,
          fileName: null,
          builtIn: null,
          showFileName: false,
          status: 'clean',
        },
      ],
      problems: [],
    }),
  ),
  createStarterTheme: vi.fn(),
  openThemesFolder: vi.fn(),
  requestRevealPath: vi.fn(),
  getActiveTheme: vi.fn(() => new Promise(() => {})),
  onCmdrThemeChanged: vi.fn(() => Promise.resolve(() => {})),
  setThemeSupport: vi.fn(() => Promise.resolve()),
}))

let target: HTMLDivElement
let component: ReturnType<typeof mount> | undefined

async function mountSection(): Promise<HTMLDivElement> {
  target = document.createElement('div')
  document.body.appendChild(target)
  component = mount(AppearanceSection, { target, props: { searchQuery: '' } })
  await tick()
  await tick()
  return target
}

function row(id: string): HTMLElement {
  const el = target.querySelector<HTMLElement>(`[id="setting-${id}"]`)
  if (!el) throw new Error(`no row for ${id}`)
  return el
}

function noteOf(id: string): string | null {
  return row(id).querySelector('.setting-disabled-note')?.textContent.trim() ?? null
}

beforeEach(() => {
  state.colorMix = true
  state.locked = new Set()
  state.accent = null
  state.forcedAppearance = null
  state.theme = null
})

afterEach(() => {
  if (component) void unmount(component)
  component = undefined
  target.remove()
})

describe('the Theme row', () => {
  it('works where themes can apply', async () => {
    await mountSection()
    expect(row('theme.active').classList.contains('disabled')).toBe(false)
    expect(row('theme.active').querySelector('.select-trigger')?.hasAttribute('disabled')).toBe(false)
  })

  it('turns off below Safari 16.4, naming the update, and the dropdown points at the note', async () => {
    state.colorMix = false
    await mountSection()
    expect(noteOf('theme.active')).toBe('Themes need a newer system web view. Update your system to use them.')
    const trigger = row('theme.active').querySelector('.select-trigger')
    expect(trigger?.hasAttribute('disabled')).toBe(true)
    const noteId = row('theme.active').querySelector('.setting-disabled-note')?.id
    expect(trigger?.getAttribute('aria-describedby')).toBe(noteId)
  })
})

describe('rows a theme locks', () => {
  it('leaves Light / Dark / System and App color alone with no theme', async () => {
    await mountSection()
    expect(noteOf('theme.mode')).toBeNull()
    expect(noteOf('appearance.appColor')).toBeNull()
  })

  it('locks Light / Dark / System while the theme forces an appearance, described by the note', async () => {
    state.forcedAppearance = 'dark'
    await mountSection()
    expect(noteOf('theme.mode')).toBe('Set by your theme. Pick another theme to change it.')
    const noteId = row('theme.mode').querySelector('.setting-disabled-note')?.id
    const group = row('theme.mode').querySelector('[aria-describedby]')
    expect(group?.getAttribute('aria-describedby')).toBe(noteId)
    for (const button of row('theme.mode').querySelectorAll('button.tg-item')) {
      expect(button.hasAttribute('disabled')).toBe(true)
    }
  })

  it("locks App color while the theme sets an accent, and shows the theme's swatch as picked", async () => {
    state.accent = { kind: 'color', hex: '#00aaaa' }
    await mountSection()
    expect(noteOf('appearance.appColor')).toBe('Set by your theme. Pick another theme to change it.')
    const group = row('appearance.appColor').querySelector('[role="radiogroup"]')
    const noteId = row('appearance.appColor').querySelector('.setting-disabled-note')?.id
    expect(group?.getAttribute('aria-describedby')).toBe(noteId)
    const radios = Array.from(row('appearance.appColor').querySelectorAll<HTMLInputElement>('input[type="radio"]'))
    expect(radios.map((radio) => [radio.value, radio.checked, radio.disabled])).toEqual([
      ['system', false, true],
      ['cmdr-gold', false, true],
      ['theme', true, true],
    ])
    expect(row('appearance.appColor').textContent).toContain('Your theme’s color')
  })

  it('shows the system option as picked for a theme that follows the OS accent', async () => {
    state.accent = { kind: 'system' }
    await mountSection()
    const checked = row('appearance.appColor').querySelector<HTMLInputElement>('input[type="radio"]:checked')
    expect(checked?.value).toBe('system')
  })

  it("shows the organization's note instead where a managed policy pins the setting", async () => {
    state.forcedAppearance = 'dark'
    state.accent = { kind: 'color', hex: '#00aaaa' }
    state.locked = new Set(['theme.mode', 'appearance.appColor'])
    await mountSection()
    expect(noteOf('theme.mode')).toBe('Your organization manages this setting.')
    expect(noteOf('appearance.appColor')).toBe('Your organization manages this setting.')
  })
})
