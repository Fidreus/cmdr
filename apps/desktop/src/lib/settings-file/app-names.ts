/**
 * What the apps are called that a settings file picks, so the summary can say "Edit files in: Zed"
 * where the file holds an id or a path.
 *
 * ❗ The file could come from anyone, so a path in it only gives its own last part: nothing here
 * looks at the disk for it. An id goes to the same lists the two rows in Settings show.
 */

import { listTerminalApps, listTextEditors, type SettingsImportSummary } from '#lib/tauri-commands/index.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { SYSTEM_DEFAULT_EDITOR_CHOICE } from '#lib/text-editor/text-editor-choice.js'

const log = getAppLogger('settings')

/** Each app-picking setting's app, by the setting's id. One nobody could name isn't in it. */
export type AppNames = Partial<Record<string, string>>

type Lookup = (choice: string) => Promise<string | undefined>

const LOOKUPS: Partial<Record<string, Lookup>> = {
  'behavior.textEditorApp': async (choice) => {
    const { data } = await listTextEditors(choice)
    if (choice !== SYSTEM_DEFAULT_EDITOR_CHOICE) return data.apps.find((app) => app.id === choice)?.displayName
    return data.defaultAppName === null
      ? tString('settings.behavior.textEditorApp.systemDefaultUnnamed')
      : tString('settings.behavior.textEditorApp.systemDefault', { app: data.defaultAppName })
  },
  'behavior.openTerminalHereApp': async (choice) => {
    const { data } = await listTerminalApps(choice)
    return data.apps.find((app) => app.id === choice)?.displayName
  },
}

/** `Zed` of `/Applications/Zed.app` or `C:\Tools\Zed.exe`, or `undefined` when it's no path. */
function nameInPath(choice: string): string | undefined {
  if (!/[/\\]/.test(choice)) return undefined
  const last = choice.split(/[/\\]/).findLast((part) => part !== '')
  return last?.replace(/\.(app|exe)$/i, '')
}

/** Names the apps the summary leaves to the person. An app that isn't on this computer keeps its id. */
export async function appNamesFor({ setYourself }: SettingsImportSummary): Promise<AppNames> {
  const names: AppNames = {}
  await Promise.all(
    setYourself.map(async (item) => {
      if (item.type !== 'setting' || typeof item.value !== 'string' || item.value === '') return
      const { id, value } = item
      const lookup = LOOKUPS[id]
      if (lookup === undefined) return
      try {
        names[id] = nameInPath(value) ?? (await lookup(value)) ?? value
      } catch (error) {
        log.warn('Naming the app in {id} didn’t work: {error}', { id, error })
      }
    }),
  )
  return names
}
