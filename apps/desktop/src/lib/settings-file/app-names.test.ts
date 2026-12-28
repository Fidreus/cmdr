/** Which name the summary gives an app a settings file picks, and that a path in the file is never looked up. */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { SettingsImportSummary, SetYourself } from '#lib/tauri-commands/index.js'
import { appNamesFor } from './app-names'
import { setYourselfItems } from './settings-file-text'

const m = vi.hoisted(() => ({ editors: vi.fn(), terminals: vi.fn() }))
vi.mock('#lib/tauri-commands/index.js', async (importActual) => ({
  ...(await importActual<typeof import('#lib/tauri-commands/index.js')>()),
  listTextEditors: m.editors,
  listTerminalApps: m.terminals,
}))

const EDITOR = 'behavior.textEditorApp'
const TERMINAL = 'behavior.openTerminalHereApp'

function summaryOf(...setYourself: SetYourself[]): SettingsImportSummary {
  return {
    token: 't1',
    settings: [],
    shortcuts: [],
    favorites: [],
    letters: 0,
    servers: [],
    presets: [],
    themes: [],
    alreadyHere: 0,
    setYourself,
    skipped: [],
    moreSkipped: 0,
    backupFolder: '/data/backup',
  }
}

async function said(id: string, value: string): Promise<string[]> {
  const summary = summaryOf({ type: 'setting', id, value })
  return setYourselfItems(summary, await appNamesFor(summary))
}

beforeEach(() => {
  const app = (id: string, displayName: string) => ({ id, displayName, icon: null })
  m.editors.mockReset().mockResolvedValue({
    timedOut: false,
    data: { defaultAppName: 'TextEdit', defaultAppIcon: null, apps: [app('com.example.editor', 'Test Editor')] },
  })
  m.terminals.mockReset().mockResolvedValue({
    timedOut: false,
    data: { chosenId: null, defaultId: null, apps: [app('com.example.terminal', 'Test Terminal')] },
  })
})

describe('an app a settings file picks', () => {
  it.each([
    [EDITOR, 'com.example.editor', 'Edit files in: Test Editor'],
    [EDITOR, 'system', 'Edit files in: System default (TextEdit)'],
    [TERMINAL, 'com.example.terminal', 'Open terminal here uses: Test Terminal'],
    // Not on this computer: the id still says which one it was.
    [EDITOR, 'com.example.gone', 'Edit files in: com.example.gone'],
  ])('%s with %s reads "%s"', async (id, value, text) => {
    expect(await said(id, value)).toEqual([text])
  })

  it.each([
    ['/Applications/Test Editor.app', 'Edit files in: Test Editor'],
    ['/Applications/Test Editor.app/', 'Edit files in: Test Editor'],
    [String.raw`C:\Tools\TestEditor.exe`, 'Edit files in: TestEditor'],
    [String.raw`\\testnas.local\share\TestEditor.exe`, 'Edit files in: TestEditor'],
  ])('a path (%s) is named by its last part, with nothing looked up', async (value, text) => {
    expect(await said(EDITOR, value)).toEqual([text])
    expect(m.editors).not.toHaveBeenCalled()
  })

  it('still names the setting when the list doesn’t come', async () => {
    m.editors.mockRejectedValue(new Error('no answer'))
    expect(await said(EDITOR, 'com.example.editor')).toEqual(['Edit files in'])
  })

  it('leaves every other free text to its setting’s name', async () => {
    expect(await said('fileOperations.adbBinaryPath', '/opt/adb')).toHaveLength(1)
    expect((await said('fileOperations.adbBinaryPath', '/opt/adb'))[0]).not.toContain('/opt')
  })
})
