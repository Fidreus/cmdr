import { describe, expect, it } from 'vitest'
import { parseSyncAsk } from './sync-ask'

describe('parseSyncAsk', () => {
  it('reads the propose_sync payload', () => {
    expect(
      parseSyncAsk({
        left: { volumeId: 'root', path: '/a' },
        right: { volumeId: 'smb-testnas.local', path: '/b' },
        mode: 'updateRight',
        options: { by: 'content', subfolders: false, includeHidden: true, filter: { include: ['*.txt'], exclude: [] } },
        proposal: 'prop-1',
        initiator: 'agent',
        guard: true,
      }),
    ).toEqual({
      left: { volumeId: 'root', path: '/a' },
      right: { volumeId: 'smb-testnas.local', path: '/b' },
      mode: 'updateRight',
      options: { by: 'content', subfolders: false, includeHidden: true, filter: { include: ['*.txt'], exclude: [] } },
      proposal: 'prop-1',
    })
  })

  it('leaves out what’s malformed, so the dialog’s own defaults stand', () => {
    expect(
      parseSyncAsk({
        left: { volumeId: 3, path: '/a' },
        right: 'nope',
        mode: 'deleteEverything',
        options: { by: 'vibes', subfolders: 'yes', filter: { include: [1] } },
      }),
    ).toEqual({ left: undefined, right: undefined, mode: undefined, options: undefined, proposal: undefined })
  })

  it('an empty options object is no options', () => {
    expect(parseSyncAsk({ options: {} }).options).toBeUndefined()
  })
})
