/**
 * Which SFTP pane opens at its server's landing once connected: one whose volume was picked,
 * ❌ never one somebody sent to the root. Driven through `navigate()`, which sets the mark.
 */
import { beforeEach, describe, expect, it } from 'vitest'
import { commitPathFromListing, navigate } from './navigate'
import { openingPathOf } from './opening-path'
import { flush, makeHarness, type Harness } from './navigate.test-fixtures'

const ID = 'sftp-nas'
const ROOT = 'sftp://test_user_1@testnas.local:22/srv/data'
const HOME = `${ROOT}/home`

describe('openingPathOf', () => {
  let h: Harness
  let state: 'saved' | 'direct'

  beforeEach(() => {
    h = makeHarness()
    state = 'saved'
    h.deps.getVolumeConnectionStateById = () => state
  })

  const pick = (volumeId = ID, path = ROOT) =>
    navigate({ pane: 'left', to: { selectVolume: { volumeId, path } }, source: 'user' }, h.deps)

  it('finds the best path for a picked server, as one that is live', async () => {
    pick()
    const open = openingPathOf(h.deps, 'left')
    h.determineNavigationPath.mockClear()
    h.determineNavigationPath.mockResolvedValue(HOME)
    expect(await open?.()).toBe(HOME)
    expect(h.determineNavigationPath).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ volumeId: ID, volumePath: ROOT, targetPath: ROOT, connectionState: 'direct' }),
    )
  })

  it('leaves a root somebody asked for: Go to path, an agent, a restored tab', () => {
    navigate({ pane: 'left', to: { goTo: { volumeId: ID, path: ROOT } }, source: 'mcp' }, h.deps)
    expect(openingPathOf(h.deps, 'left')).toBeNull()

    const restored = makeHarness({ left: { volumeId: ID, path: ROOT } })
    expect(openingPathOf(restored.deps, 'left')).toBeNull()
  })

  it('leaves a folder the pick named, and every other protocol', () => {
    pick(ID, `${ROOT}/photos`)
    expect(openingPathOf(h.deps, 'left')).toBeNull()
    pick('ext', '/Volumes/Ext')
    expect(openingPathOf(h.deps, 'left')).toBeNull()
  })

  it('is over once a folder opened there', () => {
    pick()
    commitPathFromListing(h.deps, 'left', ROOT)
    expect(openingPathOf(h.deps, 'left')).toBeNull()
  })

  it('marks the new tab a pinned one forks', () => {
    h.tab('left').pinned = true
    pick()
    expect(openingPathOf(h.deps, 'left')).not.toBeNull()
  })

  it('never remembers a root nobody saw, which would win over the home folder next time', async () => {
    pick()
    h.lastUsedRecords.length = 0
    pick('ext', '/Volumes/Ext')
    expect(h.lastUsedRecords, 'the dial was called off').toEqual([])

    pick()
    h.lastUsedRecords.length = 0
    navigate({ pane: 'left', to: { selectVolume: { volumeId: ID, path: HOME } }, source: 'user' }, h.deps)
    expect(h.lastUsedRecords, 'the connect’s own landing').toEqual([])
    await flush()
  })

  it('remembers a root the pane really showed', () => {
    state = 'direct'
    pick()
    h.lastUsedRecords.length = 0
    pick('ext', '/Volumes/Ext')
    expect(h.lastUsedRecords).toEqual([{ volumeId: ID, path: ROOT }])
  })
})
