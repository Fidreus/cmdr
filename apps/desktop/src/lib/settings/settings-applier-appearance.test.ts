/**
 * The settings-applier's appearance: ONE decision of the app's light / dark appearance, from the
 * `theme.mode` setting and a custom theme's forcing `appearance`. The theme wins while it paints
 * (the theme module already yields to a managed policy pinning `theme.mode`), and switching away
 * from it lands back on `theme.mode`'s choice.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'

interface MockState {
  mode: 'light' | 'dark' | 'system'
  forced: 'light' | 'dark' | null
  painted?: () => void
  change?: (change: { id: string; value: unknown }) => void
}
const state = vi.hoisted((): MockState => ({ mode: 'system', forced: null }))
const setTheme = vi.hoisted(() => vi.fn((_: 'light' | 'dark' | null) => Promise.resolve()))

vi.mock('@tauri-apps/api/app', () => ({ setTheme }))

vi.mock('#lib/theme/theme.js', () => ({
  themeForcedAppearance: () => state.forced,
  onThemePainted: (listener: () => void) => {
    state.painted = listener
    return () => {
      state.painted = undefined
    }
  },
}))

vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>()
  const stubbed: Record<string, unknown> = {}
  for (const key of Object.keys(actual)) {
    stubbed[key] = typeof actual[key] === 'function' ? () => Promise.resolve() : actual[key]
  }
  return stubbed
})

vi.mock('#lib/settings/index.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('#lib/settings/index.js')>()
  return {
    ...actual,
    getSetting: ((id: string) => (id === 'theme.mode' ? state.mode : actual.getSetting(id as never))) as never,
    initializeSettings: vi.fn().mockResolvedValue(undefined),
    onSettingChange: (listener: (change: { id: string; value: unknown }) => void) => {
      state.change = listener
      return () => {
        state.change = undefined
      }
    },
  }
})

import { initSettingsApplier, cleanupSettingsApplier } from './settings-applier'

/** Lets the applier's dynamic `@tauri-apps/api/app` import and its `setTheme` call land. */
async function settled(): Promise<void> {
  await vi.waitFor(() => {
    expect(setTheme).toHaveBeenCalled()
  })
}

/** The theme module painted a new answer. */
async function themePainted(forced: 'light' | 'dark' | null): Promise<void> {
  state.forced = forced
  setTheme.mockClear()
  state.painted?.()
  await new Promise((resolve) => setTimeout(resolve, 0))
}

beforeEach(() => {
  state.mode = 'system'
  state.forced = null
  setTheme.mockClear()
})

afterEach(() => {
  cleanupSettingsApplier()
})

describe('settings-applier: appearance', () => {
  it("applies `theme.mode` at startup when no theme forces one ('system' is Tauri's null)", async () => {
    await initSettingsApplier()
    await settled()
    expect(setTheme).toHaveBeenLastCalledWith(null)
  })

  it("lets a painting theme's forcing appearance win over `theme.mode`", async () => {
    state.mode = 'light'
    state.forced = 'dark'
    await initSettingsApplier()
    await settled()
    expect(setTheme).toHaveBeenLastCalledWith('dark')
  })

  it("follows a theme that starts forcing, and restores `theme.mode`'s choice when it stops", async () => {
    state.mode = 'light'
    await initSettingsApplier()
    await settled()
    await themePainted('dark')
    expect(setTheme).toHaveBeenLastCalledWith('dark')
    await themePainted(null)
    expect(setTheme).toHaveBeenLastCalledWith('light')
  })

  it('keeps the forced appearance when `theme.mode` changes under it, and takes the new mode after', async () => {
    state.forced = 'dark'
    await initSettingsApplier()
    await settled()
    setTheme.mockClear()
    state.mode = 'light'
    state.change?.({ id: 'theme.mode', value: 'light' })
    await new Promise((resolve) => setTimeout(resolve, 0))
    expect(setTheme).not.toHaveBeenCalled()
    await themePainted(null)
    expect(setTheme).toHaveBeenLastCalledWith('light')
  })

  it('sends nothing on a repaint that changes nothing (a scheme flip)', async () => {
    await initSettingsApplier()
    await settled()
    await themePainted(null)
    expect(setTheme).not.toHaveBeenCalled()
  })
})
