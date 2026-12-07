/**
 * What `syncPresetsHost` hands the shared Presets control, over a real session whose IPC is
 * mocked: the list and the loaded preset, whether the settings still match it ("(edited)"), each
 * call reaching its preset command (and the session re-comparing on a load), a save past the cap
 * answering its typed refusal, and the dialog's keys and words.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { SyncPreset } from '#lib/tauri-commands/sync.js'
import { SYNC_PRESET_MESSAGES, syncPresetsHost } from './presets-host'
import { createSyncState, type SyncState } from './sync-state.svelte'
import { REQUEST, primeIpc } from './sync-a11y-fixtures'

const { ipc } = vi.hoisted(() => ({
  ipc: Object.fromEntries(
    [
      'syncOpen',
      'syncWaitReady',
      'syncCancel',
      'syncClose',
      'syncGetRows',
      'syncSetExpanded',
      'syncSetFilters',
      'syncSetAction',
      'syncResetAction',
      'syncSetOptions',
      'syncCompareContents',
      'syncSummary',
      'syncStart',
      'onSyncWalkProgress',
      'onSyncContentProgress',
      'getSyncPresets',
      'saveSyncPreset',
      'deleteSyncPreset',
      'renameSyncPreset',
      'moveSyncPreset',
      'getSyncLastSettings',
      'saveSyncLastSettings',
    ].map((name) => [name, vi.fn()]),
  ),
}))
vi.mock('#lib/tauri-commands/sync.js', () => ipc)

/** A preset holding the request's own folders and mode, and one that differs only in mode. */
const HERE: SyncPreset = {
  id: 'p1',
  name: 'Documents to NAS',
  left: REQUEST.left,
  right: REQUEST.right,
  mode: 'mirrorRight',
}
const OTHER: SyncPreset = { id: 'p2', name: 'Photos', left: REQUEST.left, right: REQUEST.right, mode: 'bothWays' }

let tool: SyncState | undefined
beforeEach(() => {
  vi.clearAllMocks()
  primeIpc(ipc)
  ipc.getSyncPresets.mockResolvedValue([HERE, OTHER])
  ipc.syncSetOptions.mockImplementation((): unknown => ipc.syncWaitReady())
})
afterEach(() => {
  tool?.dispose()
  tool = undefined
})

async function openHost() {
  tool = createSyncState({ request: REQUEST, includeHiddenDefault: false, progressIntervalMs: () => 200 })
  await tool.open()
  await tool.loadPresets()
  return { tool, host: syncPresetsHost(tool) }
}

describe('syncPresetsHost', () => {
  it('lists the saved presets, none loaded at first', async () => {
    const { host } = await openHost()
    expect(host.presets.map((preset) => preset.name)).toEqual(['Documents to NAS', 'Photos'])
    expect(host.loadedId).toBeNull()
    expect(host.edited).toBe(false)
  })

  it('matches a preset holding the dialog’s folders and mode, and not one with another mode', async () => {
    const { host } = await openHost()
    expect(host.matches(HERE)).toBe(true)
    expect(host.matches(OTHER)).toBe(false)
    expect(host.matches({ ...HERE, right: { volumeId: 'root', path: '/tmp/test_other' } })).toBe(false)
  })

  it('finds a preset by name, ignoring case and spaces around it', async () => {
    const { host } = await openHost()
    expect(host.presetNamed('  photos ')?.id).toBe('p2')
    expect(host.presetNamed('Videos')).toBeUndefined()
  })

  it('loading a preset takes its mode, re-compares, and says "(edited)" once a knob moves', async () => {
    const { tool, host } = await openHost()
    await host.load('p2')
    expect(host.loadedId).toBe('p2')
    expect(tool.mode).toBe('bothWays')
    expect(ipc.syncSetOptions).toHaveBeenCalledWith('S', 'bothWays', expect.anything())
    expect(host.edited).toBe(false)

    tool.setMode('updateRight')
    expect(host.edited).toBe(true)
  })

  it('saves the dialog’s settings under a new name and loads it', async () => {
    const { host } = await openHost()
    ipc.saveSyncPreset.mockImplementation((preset: SyncPreset) =>
      Promise.resolve({ ok: true, value: [HERE, OTHER, preset] }),
    )
    expect(await host.save('  Backups ')).toBeNull()
    const saved = ipc.saveSyncPreset.mock.calls[0][0] as SyncPreset
    expect(saved).toMatchObject({ name: 'Backups', left: REQUEST.left, right: REQUEST.right, mode: 'mirrorRight' })
    expect(host.presets).toHaveLength(3)
    expect(host.loadedId).toBe(saved.id)
  })

  it('saving under a taken name keeps that preset’s id', async () => {
    const { host } = await openHost()
    ipc.saveSyncPreset.mockResolvedValue({ ok: true, value: [HERE, OTHER] })
    await host.save('PHOTOS')
    expect(ipc.saveSyncPreset).toHaveBeenCalledWith(expect.objectContaining({ id: 'p2', name: 'PHOTOS' }))
    expect(host.loadedId).toBe('p2')
  })

  it('a save past the cap answers the refusal and keeps the list', async () => {
    const { host } = await openHost()
    ipc.saveSyncPreset.mockResolvedValue({ ok: false, error: { type: 'listFull', max: 50 } })
    expect(await host.save('One too many')).toEqual({ type: 'listFull', max: 50 })
    expect(host.presets).toHaveLength(2)
    expect(host.loadedId).toBeNull()
  })

  it('update saves the dialog’s settings over the preset, under its own name', async () => {
    const { host } = await openHost()
    ipc.saveSyncPreset.mockResolvedValue({ ok: true, value: [HERE, { ...OTHER, mode: 'mirrorRight' }] })
    await host.update('p2')
    expect(ipc.saveSyncPreset).toHaveBeenCalledWith(
      expect.objectContaining({ id: 'p2', name: 'Photos', mode: 'mirrorRight' }),
    )
    expect(host.loadedId).toBe('p2')
    expect(host.presets[1].mode).toBe('mirrorRight')
  })

  it('rename, move, and delete reach their commands and take the list they answer', async () => {
    const { host } = await openHost()
    ipc.renameSyncPreset.mockResolvedValue([HERE, { ...OTHER, name: 'Pictures' }])
    await host.rename({ id: 'p2', name: ' Pictures ' })
    expect(ipc.renameSyncPreset).toHaveBeenCalledWith('p2', 'Pictures')
    expect(host.presets[1].name).toBe('Pictures')

    ipc.moveSyncPreset.mockResolvedValue([OTHER, HERE])
    await host.move({ id: 'p2', direction: 'up' })
    expect(ipc.moveSyncPreset).toHaveBeenCalledWith('p2', 'up')
    expect(host.presets.map((preset) => preset.id)).toEqual(['p2', 'p1'])

    await host.load('p1')
    ipc.deleteSyncPreset.mockResolvedValue([OTHER])
    await host.delete('p1')
    expect(ipc.deleteSyncPreset).toHaveBeenCalledWith('p1')
    expect(host.presets.map((preset) => preset.id)).toEqual(['p2'])
    expect(host.loadedId).toBeNull()
  })

  it('names the dialog’s own commands, words, and log feature', async () => {
    const { host } = await openHost()
    expect(host.commands).toEqual({ open: 'synchronizeFolders.openPresets', save: 'synchronizeFolders.savePreset' })
    expect(host.messages).toBe(SYNC_PRESET_MESSAGES)
    expect(host.logFeature).toBe('sync')
  })
})
