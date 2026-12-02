// Appearance / system-environment wrappers: typed `on*` event listeners over the
// `tauri-specta` `events.*` helpers, plus the one-shot reads of the current OS
// appearance/accessibility state (accent color, display accessibility options, text-size
// multiplier, localized system strings).

import { commands, events } from '#lib/ipc/bindings.js'
import { forwardIpc, listenEvent } from './ipc-types'

/** Reads the current OS accent color as `#rrggbb`, plus the shades the OS fills controls with, where it names them. */
export const getAccentColor = forwardIpc(() => commands.getAccentColor)

/**
 * Reads the macOS Accessibility > Display options the UI mirrors (Reduce transparency,
 * Increase contrast, Differentiate without color). All off outside macOS.
 */
export const getDisplayAccessibility = forwardIpc(() => commands.getDisplayAccessibility)

/**
 * Reads just the macOS "reduce transparency" state, for the window openers that pick a
 * native material before the window exists.
 */
export async function getShouldReduceTransparency(): Promise<boolean> {
  return (await commands.getDisplayAccessibility()).reduceTransparency
}

/**
 * Reads the macOS 27 Appearance > Liquid Glass slider: `0` clearest to `1` most tinted, or
 * `null` when macOS reports none.
 */
export const getGlassTintAmount = forwardIpc(() => commands.getGlassTintAmount)

/** Reads the current macOS Accessibility text-size multiplier (1.0 = default). */
export const getSystemTextSizeMultiplier = forwardIpc(() => commands.getSystemTextSizeMultiplier)

/** Reads OS-localized system strings (folder names, menu labels) for the app locale. */
export const getLocalizedSystemStrings = forwardIpc(() => commands.getLocalizedSystemStrings)

/**
 * Reads both OS locale answers: the UI language the preference list points at
 * (the first catalog we ship that the user can read), and the tag whose
 * conventions dates and numbers follow, composed from the OS's language and
 * region. Either half is `null` when the OS has no answer, which is both halves
 * off macOS, where the webview's own default stands.
 */
export const getOsLocales = forwardIpc(() => commands.getOsLocales)

/**
 * Subscribes to OS accent-color (or light/dark appearance) changes. The
 * payload's `accent` is the fresh answer, as `getAccentColor` returns it.
 */
export const onAccentColorChanged = listenEvent(() => events.accentColorChanged)

/**
 * Subscribes to macOS Accessibility text-size changes. The payload's
 * `multiplier` is the new system text-size multiplier (1.0 = default).
 */
export const onSystemTextSizeChanged = listenEvent(() => events.systemTextSizeChanged)

/**
 * Subscribes to a live OS locale change: the user reordered their macOS
 * language preferences, or moved their region, and one of the two answers
 * actually moved. The payload's `locales` is the fresh pair, the same value
 * `getOsLocales()` would return now. Backend-deduplicated, so every event
 * carries a real change (`src-tauri/src/intl/live_locale.rs`).
 */
export const onOsLocalesChanged = listenEvent(() => events.osLocalesChanged)

/**
 * Subscribes to macOS Accessibility > Display option changes. The payload's `options`
 * is the fresh full set. Drives the `reduce-transparency`, `increase-contrast`, and
 * `differentiate-without-color` classes on `<html>` (see `#lib/display-accessibility`).
 */
export const onDisplayAccessibilityChanged = listenEvent(() => events.displayAccessibilityChanged)

/**
 * Subscribes to macOS 27 Liquid Glass slider moves, re-read each time the app becomes
 * active. The payload's `amount` is the new value, or `null` when macOS reports none.
 * Drives `--glass-tint` on `<html>` (see `#lib/glass-material`).
 */
export const onGlassTintChanged = listenEvent(() => events.glassTintChanged)
