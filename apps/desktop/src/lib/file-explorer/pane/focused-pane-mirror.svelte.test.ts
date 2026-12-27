import { describe, expect, it, vi, beforeEach } from 'vitest'
import { flushSync } from 'svelte'

const { updateFocusedPane } = vi.hoisted(() => ({ updateFocusedPane: vi.fn<(pane: string) => Promise<void>>() }))
vi.mock('#lib/tauri-commands/index.js', () => ({ updateFocusedPane }))

import { initFocusedPaneMirror } from './focused-pane-mirror.svelte'

const sent = () => updateFocusedPane.mock.calls.map(([pane]) => pane)

describe('the backend’s copy of the focused pane', () => {
  const store = $state<{ pane: 'left' | 'right'; initialized: boolean }>({ pane: 'left', initialized: false })

  beforeEach(() => {
    updateFocusedPane.mockReset().mockResolvedValue(undefined)
    Object.assign(store, { pane: 'left', initialized: false })
  })

  const mirrored = () =>
    $effect.root(() => {
      initFocusedPaneMirror({ getInitialized: () => store.initialized, getFocusedPane: () => store.pane })
    })

  it('starts with the restored pane, ❌ not the default from before', () => {
    const stop = mirrored()
    flushSync()
    store.pane = 'right'
    flushSync()
    expect(sent()).toEqual([])
    store.initialized = true
    flushSync()
    expect(sent()).toEqual(['right'])
    stop()
  })

  it('sends one at a time, so the newest focus arrives last, even past a failure', async () => {
    let fail = (_: Error): void => {}
    updateFocusedPane.mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          fail = reject
        }),
    )
    store.initialized = true
    const stop = mirrored()
    flushSync()
    for (const pane of ['right', 'left', 'right'] as const) {
      store.pane = pane
      flushSync()
    }
    expect(sent()).toEqual(['left'])
    fail(new Error('gone'))
    await vi.waitFor(() => {
      expect(sent()).toEqual(['left', 'right'])
    })
    stop()
  })
})
