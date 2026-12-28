/**
 * "Export settings" and "Import settings", behind the two rows in Settings and the two palette
 * commands. One flow per window: each window that offers it mounts `SettingsFileDialogs.svelte`, which
 * renders `settingsFileFlow.view`.
 *
 * The backend reads the file once and keeps its content. This side hands back what the registries
 * say, shows the summary, and passes on the yes: `src-tauri/src/settings_file/CLAUDE.md`.
 */

import {
  applySettingsImport,
  asSettingsFileError,
  chooseSaveTarget,
  exportSettingsFile,
  pickOneAsAppPath,
  readSettingsFile,
  reviewSettingsImport,
} from '#lib/tauri-commands/index.js'
import type { SettingsFileError, SettingsImportSummary } from '#lib/tauri-commands/index.js'
import { flushSettingsChanges } from '#lib/settings/settings-store.js'
import { noticeIfPickerRefused } from '#lib/updates/picker-refused.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { appNamesFor, type AppNames } from './app-names'
import { judgeSettings, judgeShortcuts } from './registry-verdicts'

const log = getAppLogger('settings')

/** What the dialog shows. */
export type SettingsFileView =
  | { kind: 'exported'; path: string; themesLeftOut: string[] }
  | { kind: 'review'; summary: SettingsImportSummary; appNames: AppNames; applying: boolean }
  /** `newServers`: the import added servers, which came without their passwords. */
  | { kind: 'imported'; backupFolder: string; newServers: boolean }
  | { kind: 'problem'; during: 'export' | 'import'; problem: SettingsFileError }

interface FlowState {
  view: SettingsFileView | null
  /** Between a click and its dialog (a picker is up, or the file is being read), so both buttons wait. */
  busy: boolean
}

export const settingsFileFlow = $state<FlowState>({ view: null, busy: false })

/** Runs one attempt at a time. A bridge that broke has no reason of its own, so it gets `fallback`. */
async function attempt(
  during: 'export' | 'import',
  fallback: SettingsFileError,
  run: () => Promise<void>,
): Promise<void> {
  if (settingsFileFlow.busy) return
  settingsFileFlow.busy = true
  try {
    await run()
  } catch (error: unknown) {
    const problem = asSettingsFileError(error)
    if (problem === null) log.warn('The settings {during} didn’t answer: {error}', { during, error })
    settingsFileFlow.view = { kind: 'problem', during, problem: problem ?? fallback }
  } finally {
    settingsFileFlow.busy = false
  }
}

/** The day in the file's name, in this computer's time zone. */
function today(): string {
  const now = new Date()
  const two = (n: number): string => String(n).padStart(2, '0')
  return `${String(now.getFullYear())}-${two(now.getMonth() + 1)}-${two(now.getDate())}`
}

/** Asks where to, and saves everything the person set up there. */
export async function startSettingsExport(): Promise<void> {
  if (settingsFileFlow.view !== null) return
  await attempt('export', { type: 'notWritten' }, async () => {
    const target = await chooseSaveTarget({
      defaultPath: `cmdr-settings-${today()}.json`,
      filters: [{ name: 'JSON', extensions: ['json'] }],
    })
    if (target.kind === 'cancelled') {
      await noticeIfPickerRefused()
      return
    }
    if (target.kind === 'refused') {
      settingsFileFlow.view = { kind: 'problem', during: 'export', problem: { type: 'notWritten' } }
      return
    }
    const report = await exportSettingsFile(target.path)
    settingsFileFlow.view = { kind: 'exported', path: target.path, themesLeftOut: report.themesLeftOut }
  })
}

/** Asks which file, and shows what importing it would do. */
export async function startSettingsImport(): Promise<void> {
  if (settingsFileFlow.view !== null) return
  await attempt('import', { type: 'unreadable' }, async () => {
    const path = await pickOneAsAppPath({ filters: [{ name: 'JSON', extensions: ['json'] }] })
    if (path === null) {
      await noticeIfPickerRefused()
      return
    }
    const file = await readSettingsFile(path)
    const summary = await reviewSettingsImport(file.token, judgeSettings(file.settings), judgeShortcuts(file.shortcuts))
    settingsFileFlow.view = { kind: 'review', summary, appNames: await appNamesFor(summary), applying: false }
  })
}

/** The person's yes to the summary on screen. */
export async function confirmSettingsImport(): Promise<void> {
  const view = settingsFileFlow.view
  if (view?.kind !== 'review' || view.applying) return
  const { token, servers } = view.summary
  settingsFileFlow.view = { ...view, applying: true }
  // The answer that never came may have changed something, so the fallback is the one that says to restart.
  await attempt('import', { type: 'notUndone' }, async () => {
    // A change this window made a moment ago is the person's too, and belongs in the backup.
    await flushSettingsChanges()
    const backupFolder = await applySettingsImport(token)
    settingsFileFlow.view = { kind: 'imported', backupFolder, newServers: servers.length > 0 }
  })
}

/** Closes the dialog. An import that's running can't be walked away from. */
export function closeSettingsFileDialog(): void {
  if (settingsFileFlow.view?.kind === 'review' && settingsFileFlow.view.applying) return
  settingsFileFlow.view = null
}
