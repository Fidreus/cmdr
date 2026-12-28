/** What the dialog shows at each step, and that nothing is imported before a yes, or twice. */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { SettingsFileToCheck, SettingsImportSummary } from '#lib/tauri-commands/index.js'
import { SettingsFileFailure } from '#lib/tauri-commands/index.js'
import {
  closeSettingsFileDialog,
  confirmSettingsImport,
  settingsFileFlow,
  startSettingsExport,
  startSettingsImport,
} from './settings-file-flow.svelte'

const m = vi.hoisted(() => ({
  chooseSaveTarget: vi.fn(),
  pickOne: vi.fn(),
  exportFile: vi.fn(),
  read: vi.fn(),
  review: vi.fn(),
  apply: vi.fn(),
  flush: vi.fn(),
  pickerRefused: vi.fn(),
}))

vi.mock('#lib/tauri-commands/index.js', async (importActual) => ({
  ...(await importActual<typeof import('#lib/tauri-commands/index.js')>()),
  chooseSaveTarget: m.chooseSaveTarget,
  pickOneAsAppPath: m.pickOne,
  exportSettingsFile: m.exportFile,
  readSettingsFile: m.read,
  reviewSettingsImport: m.review,
  applySettingsImport: m.apply,
}))
vi.mock('#lib/settings/settings-store.js', async (importActual) => ({
  ...(await importActual<typeof import('#lib/settings/settings-store.js')>()),
  flushSettingsChanges: m.flush,
}))
vi.mock('#lib/updates/picker-refused.js', () => ({ noticeIfPickerRefused: m.pickerRefused }))

const FILE: SettingsFileToCheck = {
  token: 't1',
  settings: [
    { id: 'theme.mode', value: 'dark' },
    { id: 'theme.mode2', value: 'dark' },
  ],
  shortcuts: [],
}

const SUMMARY: SettingsImportSummary = {
  token: 't1',
  settings: [{ id: 'theme.mode', value: 'dark' }],
  shortcuts: [],
  favorites: [],
  letters: 0,
  servers: [],
  presets: [],
  themes: [],
  alreadyHere: 0,
  setYourself: [],
  skipped: [],
  moreSkipped: 0,
  backupFolder: '/data/settings-backups/2026-12-28_10-00-00',
}

beforeEach(() => {
  settingsFileFlow.view = null
  settingsFileFlow.busy = false
  m.chooseSaveTarget.mockReset().mockResolvedValue({ kind: 'chosen', path: '/x/cmdr-settings.json' })
  m.pickOne.mockReset().mockResolvedValue('/x/cmdr-settings.json')
  m.exportFile.mockReset().mockResolvedValue({ themesLeftOut: ['big.toml'] })
  m.read.mockReset().mockResolvedValue(FILE)
  m.review.mockReset().mockResolvedValue(SUMMARY)
  m.apply.mockReset().mockResolvedValue(SUMMARY.backupFolder)
  m.flush.mockReset().mockResolvedValue(true)
  m.pickerRefused.mockReset().mockResolvedValue(undefined)
})

describe('exporting', () => {
  it('saves where the person picked, and says where', async () => {
    await startSettingsExport()
    expect(m.exportFile).toHaveBeenCalledWith('/x/cmdr-settings.json')
    expect(settingsFileFlow.view).toEqual({
      kind: 'exported',
      path: '/x/cmdr-settings.json',
      themesLeftOut: ['big.toml'],
    })
  })

  it('does nothing on a cancel, and asks why the panel stayed away', async () => {
    m.chooseSaveTarget.mockResolvedValue({ kind: 'cancelled' })
    await startSettingsExport()
    expect(m.exportFile).not.toHaveBeenCalled()
    expect(m.pickerRefused).toHaveBeenCalledTimes(1)
    expect(settingsFileFlow.view).toBeNull()
  })

  it('shows why the file wasn’t saved', async () => {
    m.exportFile.mockRejectedValue(new SettingsFileFailure({ type: 'timedOut' }))
    await startSettingsExport()
    expect(settingsFileFlow.view).toEqual({ kind: 'problem', during: 'export', problem: { type: 'timedOut' } })
  })
})

describe('importing', () => {
  it('sends verdicts, never values, and shows the summary with nothing imported yet', async () => {
    await startSettingsImport()
    expect(m.review).toHaveBeenCalledWith(
      't1',
      [
        { id: 'theme.mode', verdict: 'changes' },
        { id: 'theme.mode2', verdict: 'invalid' },
      ],
      [],
    )
    expect(settingsFileFlow.view).toEqual({ kind: 'review', summary: SUMMARY, appNames: {}, applying: false })
    expect(m.apply).not.toHaveBeenCalled()
  })

  it('imports on a yes, once, after this window’s own changes are saved', async () => {
    await startSettingsImport()
    let finish: (folder: string) => void = () => {}
    m.apply.mockReturnValue(new Promise((resolve) => (finish = resolve)))
    const first = confirmSettingsImport()
    const second = confirmSettingsImport()
    await vi.waitFor(() => {
      expect(m.apply).toHaveBeenCalledTimes(1)
    })
    expect(m.flush.mock.invocationCallOrder[0]).toBeLessThan(m.apply.mock.invocationCallOrder[0])
    closeSettingsFileDialog()
    expect(settingsFileFlow.view).toMatchObject({ kind: 'review', applying: true })

    finish(SUMMARY.backupFolder)
    await Promise.all([first, second])
    expect(m.apply).toHaveBeenCalledTimes(1)
    expect(settingsFileFlow.view).toEqual({
      kind: 'imported',
      backupFolder: SUMMARY.backupFolder,
      newServers: false,
    })
  })

  it('remembers that servers came in, since those ask for a password', async () => {
    m.review.mockResolvedValue({ ...SUMMARY, servers: ['smb://testnas.local/public'] })
    await startSettingsImport()
    await confirmSettingsImport()
    expect(settingsFileFlow.view).toMatchObject({ kind: 'imported', newServers: true })
  })

  it('imports nothing when the person walks away', async () => {
    await startSettingsImport()
    closeSettingsFileDialog()
    await confirmSettingsImport()
    expect(m.apply).not.toHaveBeenCalled()
    expect(settingsFileFlow.view).toBeNull()
  })

  it('takes an answer that never came for one that may have changed something', async () => {
    await startSettingsImport()
    m.apply.mockRejectedValue(new Error('the bridge broke'))
    await confirmSettingsImport()
    expect(settingsFileFlow.view).toEqual({ kind: 'problem', during: 'import', problem: { type: 'notUndone' } })
  })
})
