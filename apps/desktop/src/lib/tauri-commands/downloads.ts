// Downloads event listeners. Typed `on*` wrappers over the `tauri-specta`
// `events.downloadDetected` / `events.globalShortcutFired` helpers. The watcher
// fires `download-detected` for each eligible final-form download; the global
// go-to-latest hotkey fires `global-shortcut-fired` from any app.

import { commands, events } from '#lib/ipc/bindings.js'
import { forwardIpc, listenEvent, listenVoidEvent } from './ipc-types'

/** An eligible final-form download landed in the Downloads tree (FDA-gated). */
export const onDownloadDetected = listenEvent(() => events.downloadDetected)

/** The system-wide go-to-latest hotkey (default ⌃⌥⌘J) fired. Payloadless. */
export const onGlobalShortcutFired = listenVoidEvent(() => events.globalShortcutFired)

// ============================================================================
// Downloads-watcher commands
// ============================================================================
// Callers branch on the typed `Result`/error discriminant, so these are
// passthroughs: they don't unwrap the generated `Result` shape.

/** Read-only snapshot of the downloads watcher's state. */
export const downloadsWatcherStatus = forwardIpc(() => commands.downloadsWatcherStatus)

/** Goes to the most recently observed eligible download. */
export const goToLatestDownload = forwardIpc(() => commands.goToLatestDownload)

/** Applies a Settings change (toggle + binding) to the live global-shortcut registration. */
export const setGlobalGoToLatestShortcut = forwardIpc(() => commands.setGlobalGoToLatestShortcut)

/** Re-evaluates the downloads-watcher FDA gate and starts/stops the watcher accordingly. */
export const recheckDownloadsWatcherGate = forwardIpc(() => commands.recheckDownloadsWatcherGate)
