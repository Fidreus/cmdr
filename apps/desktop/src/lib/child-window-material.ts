/**
 * How a child window with a glass page (Settings, the queue, Debug) opens: see-through over the
 * OS's own material, or opaque. See-through needs both a material the OS draws behind the webview
 * (the `windowMaterial` capability: macOS's `NSVisualEffectView`, or Mica on Windows 11, whose
 * switch is on) and Reduce transparency off.
 * Anywhere else the window opens opaque in the system appearance, so the page's translucent fill
 * sits on a solid color.
 *
 * Under a custom theme an opaque window opens on the theme's `background` (`themeWindowFill`), so
 * it shows no frame of the house color. Every opener then reports the material to Rust
 * (`reportWindowMaterial`), which owns the window's fill from there on (`src-tauri/src/themes/`).
 *
 * Gotcha/Why: the openers used to check Reduce transparency alone, so on Windows, where nothing
 * draws a material, Settings and the queue showed the windows behind them through the page
 * (real Windows 10 22H2, WebView2 157, 2026-11-19).
 */

import { Effect } from '@tauri-apps/api/window'

import { getAppLogger } from '#lib/logging/logger.js'
import { hasCapability } from '#lib/platform/index.js'
import { getShouldReduceTransparency, setWindowMaterial } from '#lib/tauri-commands/index.js'
import { paintsDarkNow, themeWindowFill } from '#lib/theme/theme.js'

const log = getAppLogger('childWindowMaterial')

export type WindowFill = [number, number, number, number]

export interface ChildWindowMaterial {
  /** Open `transparent` and apply the material with `setEffects` once the window exists. */
  glass: boolean
  /** The window's `backgroundColor`: clear behind the material, else the system appearance's fill. */
  backgroundColor: WindowFill
  /** The theme fill `backgroundColor` is, or `null` (glass, or the house fill), for `reportWindowMaterial`. */
  themeFill: WindowFill | null
}

/**
 * The effects a glass child window asks `setEffects` for: its macOS material, plus Mica for
 * Windows 11. Tauri applies the first effect the running OS knows and skips the rest, so one list
 * serves both; Mica follows the window's light or dark title bar.
 */
export function childWindowEffects(macMaterial: Effect): Effect[] {
  return [macMaterial, Effect.Mica]
}

/** The house look's opaque fill for the appearance, matching `app.css`'s `--color-bg-primary`. */
export function opaqueWindowFill(dark: boolean): WindowFill {
  return dark ? [30, 30, 30, 255] : [255, 255, 255, 255]
}

/**
 * The `backgroundColor` option for a window that always opens opaque (a viewer, a compare window,
 * the shortcuts window): the painting theme's fill, or nothing, so the house look keeps the
 * platform's default fill exactly as before themes.
 */
export function themeCreationFill(): { backgroundColor?: WindowFill } {
  const fill = themeWindowFill()
  return fill ? { backgroundColor: fill } : {}
}

/**
 * Tells Rust how the window `label` opened, and the theme fill it opened on (`null` for the house
 * fill or glass), so it repaints an opaque one's fill on every later theme change and never
 * touches a glass one. Rust records the fill as reported: when the theme moved between this
 * opener's read and the report, Rust repaints the stale one at once. Fire-and-forget: a lost
 * report costs a later fill.
 */
export function reportWindowMaterial(label: string, opaque: boolean, themeFill: WindowFill | null): void {
  setWindowMaterial(label, opaque, themeFill ? fillHex(themeFill) : null).catch((error: unknown) => {
    log.warn("Couldn't report {label}'s window material: {error}", { label, error })
  })
}

/** `[r, g, b, a]` as the payload's `#rrggbbaa`, which Rust compares fills by. */
function fillHex(fill: WindowFill): string {
  return `#${fill.map((channel) => channel.toString(16).padStart(2, '0')).join('')}`
}

/** The material for a child window about to open. A failed read opens it opaque. */
export async function childWindowMaterial(
  readReduceTransparency: () => Promise<boolean> = getShouldReduceTransparency,
): Promise<ChildWindowMaterial> {
  let glass = false
  if (hasCapability('windowMaterial')) {
    try {
      glass = !(await readReduceTransparency())
    } catch {
      glass = false
    }
  }
  if (glass) return { glass, backgroundColor: [0, 0, 0, 0], themeFill: null }
  const themeFill = themeWindowFill()
  return { glass, backgroundColor: themeFill ?? opaqueWindowFill(paintsDarkNow()), themeFill }
}
