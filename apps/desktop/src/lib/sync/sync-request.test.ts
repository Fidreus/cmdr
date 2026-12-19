import { describe, expect, it } from 'vitest'
import { resolveSyncRequest, type PaneLocation } from './sync-request'

const panes: Record<'left' | 'right', PaneLocation> = {
  left: { volumeId: 'root', path: '/Users/test_user_1/Documents' },
  right: { volumeId: 'smb-testnas.local', path: '/backup/Documents' },
}

describe('resolveSyncRequest', () => {
  it('takes both panes’ folders for a person’s ⌘S, unguarded', () => {
    const answer = resolveSyncRequest(
      undefined,
      (side) => panes[side],
      () => 'local',
    )
    expect(answer).toEqual({
      ok: true,
      request: {
        left: panes.left,
        right: panes.right,
        mode: undefined,
        options: undefined,
        proposal: null,
        initiator: 'user',
        guard: false,
      },
    })
  })

  it('refuses a pane that shows the servers list or search results, naming the side', () => {
    expect(
      resolveSyncRequest(
        undefined,
        (side) => panes[side],
        (at) => (at.volumeId === 'root' ? 'search-results' : 'smb'),
      ),
    ).toEqual({
      ok: false,
      side: 'left',
    })
    expect(
      resolveSyncRequest(
        undefined,
        (side) => panes[side],
        (at) => (at.volumeId === 'root' ? 'local' : 'network'),
      ),
    ).toEqual({
      ok: false,
      side: 'right',
    })
  })

  it('keeps a tool’s folders, mode, options, and who asked; a side it left out is the pane’s', () => {
    const named = { volumeId: 'root', path: '/tmp/test_dir_a' }
    const answer = resolveSyncRequest(
      {
        left: named,
        mode: 'mirrorRight',
        options: { by: 'sizeOnly' },
        proposal: 'prop-1',
        initiator: 'agent',
        guard: true,
      },
      (side) => panes[side],
      () => 'local',
    )
    expect(answer).toEqual({
      ok: true,
      request: {
        left: named,
        right: panes.right,
        mode: 'mirrorRight',
        options: { by: 'sizeOnly' },
        proposal: 'prop-1',
        initiator: 'agent',
        guard: true,
      },
    })
  })

  it('never asks the panes for a side the tool named', () => {
    const named = { volumeId: 'root', path: '/a' }
    const answer = resolveSyncRequest(
      { left: named, right: named, initiator: 'aiClient' },
      () => {
        throw new Error('asked a pane')
      },
      () => 'network',
    )
    expect(answer.ok).toBe(true)
  })
})
