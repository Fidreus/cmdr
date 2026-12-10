import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const themed = vi.hoisted(() => ({ fill: null as [number, number, number, number] | null, dark: false }))
const setWindowMaterial = vi.hoisted(() => vi.fn(() => Promise.resolve()))

vi.mock('#lib/tauri-commands/index.js', () => ({ getShouldReduceTransparency: vi.fn(), setWindowMaterial }))
vi.mock('#lib/theme/theme.js', () => ({
  themeWindowFill: () => themed.fill,
  paintsDarkNow: () => themed.dark,
}))

import { Effect } from '@tauri-apps/api/window'

import {
  childWindowEffects,
  childWindowMaterial,
  reportWindowMaterial,
  themeCreationFill,
} from './child-window-material'
import { withCapabilities, withCapabilitiesPossibleOn } from '#lib/platform/test-platform.js'

let restore: (() => void) | null = null

beforeEach(() => {
  themed.fill = null
  themed.dark = false
  setWindowMaterial.mockClear()
})

afterEach(() => {
  restore?.()
  restore = null
  vi.unstubAllGlobals()
})

const reads = (reduce: boolean) => () => Promise.resolve(reduce)

describe('childWindowMaterial', () => {
  it('opens see-through over the OS material on macOS', async () => {
    restore = withCapabilitiesPossibleOn('macos')
    expect(await childWindowMaterial(reads(false))).toEqual({
      glass: true,
      backgroundColor: [0, 0, 0, 0],
      themeFill: null,
    })
  })

  it('opens opaque on macOS under Reduce transparency', async () => {
    restore = withCapabilitiesPossibleOn('macos')
    expect(await childWindowMaterial(reads(true))).toEqual({
      glass: false,
      backgroundColor: [255, 255, 255, 255],
      themeFill: null,
    })
  })

  it('opens opaque on Linux, where the OS draws no material', async () => {
    restore = withCapabilitiesPossibleOn('linux')
    expect(await childWindowMaterial(reads(false))).toEqual({
      glass: false,
      backgroundColor: [255, 255, 255, 255],
      themeFill: null,
    })
  })

  // Windows 10 has no backdrop, and Windows 11's Mica waits on its switch: the backend answers
  // `windowMaterial: false` for both, so a see-through window never shows the desktop behind it.
  it('opens opaque on Windows without the material', async () => {
    restore = withCapabilities('openTerminalHere', 'fullScreen')
    expect(await childWindowMaterial(reads(false))).toEqual({
      glass: false,
      backgroundColor: [255, 255, 255, 255],
      themeFill: null,
    })
  })

  it('fills an opaque window in the dark appearance', async () => {
    themed.dark = true
    restore = withCapabilities()
    expect((await childWindowMaterial(reads(false))).backgroundColor).toEqual([30, 30, 30, 255])
  })

  it('opens opaque when the Reduce transparency read fails', async () => {
    restore = withCapabilities('windowMaterial')
    const failing = () => Promise.reject(new Error('no backend'))
    expect((await childWindowMaterial(failing)).glass).toBe(false)
  })
})

describe('childWindowEffects', () => {
  // Tauri applies the first effect the running OS knows, so the macOS material must lead and Mica
  // must be there for Windows 11.
  it('asks for the macOS material first, then Mica', () => {
    expect(childWindowEffects(Effect.Sidebar)).toEqual([Effect.Sidebar, Effect.Mica])
    expect(childWindowEffects(Effect.UnderWindowBackground)).toEqual([Effect.UnderWindowBackground, Effect.Mica])
  })
})

describe('under a custom theme', () => {
  const BLUE: [number, number, number, number] = [0, 0, 170, 255]

  it("opens an opaque glass window on the theme's background", async () => {
    themed.fill = BLUE
    restore = withCapabilitiesPossibleOn('linux')
    expect(await childWindowMaterial(reads(false))).toEqual({ glass: false, backgroundColor: BLUE, themeFill: BLUE })
  })

  it('keeps a see-through window clear, theme or not: a fill would cover the material', async () => {
    themed.fill = BLUE
    restore = withCapabilitiesPossibleOn('macos')
    expect(await childWindowMaterial(reads(false))).toEqual({
      glass: true,
      backgroundColor: [0, 0, 0, 0],
      themeFill: null,
    })
  })

  it("gives an always-opaque window the theme's fill, and the house look nothing at all", () => {
    expect(themeCreationFill()).toEqual({})
    themed.fill = BLUE
    expect(themeCreationFill()).toEqual({ backgroundColor: BLUE })
  })

  it('reports the material and the fill it opened on to Rust, which owns the fill from there', () => {
    reportWindowMaterial('settings', false, null)
    expect(setWindowMaterial).toHaveBeenCalledWith('settings', false, null)
    reportWindowMaterial('viewer-1', true, [0, 0, 170, 255])
    expect(setWindowMaterial).toHaveBeenCalledWith('viewer-1', true, '#0000aaff')
  })

  it('says which theme fill an opaque window opened on, so Rust can tell a stale one', async () => {
    themed.fill = BLUE
    restore = withCapabilitiesPossibleOn('linux')
    expect((await childWindowMaterial(reads(false))).themeFill).toEqual(BLUE)
    themed.fill = null
    expect((await childWindowMaterial(reads(false))).themeFill).toBeNull()
  })
})
