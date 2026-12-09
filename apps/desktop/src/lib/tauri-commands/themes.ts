// Custom themes: the applied theme Rust serves every window, and the frontend's reports that
// gate native fills and the watcher. `src-tauri/src/themes/CLAUDE.md`; the frontend side is
// `#lib/theme`.

import { commands, events } from '#lib/ipc/bindings.js'
import { forwardIpc, listenEvent } from './ipc-types'

/** The theme every window paints: the completed payload (`null` for the house look), problems, and policy marks. */
export const getActiveTheme = forwardIpc(() => commands.getActiveTheme)

/**
 * The main window's report of what its webview can do (`color-mix()`, forced colors). Sent at
 * launch and whenever forced colors toggle; until the first one, Rust paints no fill and runs no
 * watcher.
 */
export const setThemeSupport = forwardIpc(() => commands.setThemeSupport)

/**
 * A window opener's report: the window `label` opened `opaque` (with the creation fill the same
 * payload gives) or as glass. From here on, Rust owns the window's fill.
 */
export const setWindowMaterial = forwardIpc(() => commands.setWindowMaterial)

/** The themes to pick from: the house look, the built-ins, then the theme files in the themes folder. */
export const listThemes = forwardIpc(() => commands.listThemes)

/** Re-reads the selected theme file now ("Reload theme"). Publishes like a save would, and answers the result. */
export const reloadTheme = forwardIpc(() => commands.reloadTheme)

/**
 * Writes a starter theme file at the painting theme's values into the themes folder. Answers its
 * path and the `theme.active` value that selects it, or a typed `ThemeFolderError` the caller words.
 */
export const createStarterTheme = forwardIpc(() => commands.createStarterTheme)

/** Makes sure the themes folder exists and answers its path (or a typed `ThemeFolderError`), for a pane to show. */
export const openThemesFolder = forwardIpc(() => commands.openThemesFolder)

/** The active theme changed (a new selection, a save, a policy change). Carries `get_active_theme`'s answer. */
export const onCmdrThemeChanged = listenEvent(() => events.cmdrThemeChanged)
