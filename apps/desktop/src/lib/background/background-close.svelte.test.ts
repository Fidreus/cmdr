/**
 * The first-close sheet's state: the backend's ask puts it up and spends the once-ever flag, and
 * each way out sends its answer. The listener is registered once and torn down cleanly.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'

const { onBackgroundCloseAsked, stop } = vi.hoisted(() => ({
  onBackgroundCloseAsked: vi.fn(),
  stop: vi.fn(),
}))

vi.mock('#lib/settings/index.js', () => ({
  setSetting: vi.fn(),
}))
vi.mock('#lib/tauri-commands/index.js', () => ({
  backgroundCloseSheetShown: vi.fn(() => Promise.resolve()),
  backgroundCloseSheetAnswered: vi.fn(() => Promise.resolve()),
  onBackgroundCloseAsked,
}))

import { setSetting } from '#lib/settings/index.js'
import { backgroundCloseSheetAnswered, backgroundCloseSheetShown } from '#lib/tauri-commands/index.js'
import { backgroundCloseSheet, cleanupBackgroundCloseSheet, initBackgroundCloseSheet } from './background-close.svelte'

let ask: (() => void) | undefined

beforeEach(async () => {
  // The previous test's listener stops on a microtask; let it land before the mocks reset.
  cleanupBackgroundCloseSheet()
  await Promise.resolve()
  await Promise.resolve()
  vi.clearAllMocks()
  backgroundCloseSheet.open = false
  ask = undefined
  onBackgroundCloseAsked.mockImplementation((handler: () => void) => {
    ask = handler
    return Promise.resolve(stop)
  })
})

describe('backgroundCloseSheet', () => {
  it('opens on show, spends the once-ever flag, and tells the backend to wait', () => {
    backgroundCloseSheet.show()

    expect(backgroundCloseSheet.open).toBe(true)
    expect(setSetting).toHaveBeenCalledWith('behavior.backgroundCloseSheetShown', true)
    expect(backgroundCloseSheetShown).toHaveBeenCalledOnce()
    expect(backgroundCloseSheetAnswered).not.toHaveBeenCalled()
  })

  it('keepRunning closes the sheet and answers quit=false', () => {
    backgroundCloseSheet.show()
    backgroundCloseSheet.keepRunning()

    expect(backgroundCloseSheet.open).toBe(false)
    expect(backgroundCloseSheetAnswered).toHaveBeenCalledWith(false)
  })

  it('quit closes the sheet and answers quit=true', () => {
    backgroundCloseSheet.show()
    backgroundCloseSheet.quit()

    expect(backgroundCloseSheet.open).toBe(false)
    expect(backgroundCloseSheetAnswered).toHaveBeenCalledWith(true)
  })
})

describe('initBackgroundCloseSheet', () => {
  it('puts the sheet up when the backend asks', () => {
    initBackgroundCloseSheet()
    expect(backgroundCloseSheet.open).toBe(false)

    ask?.()

    expect(backgroundCloseSheet.open).toBe(true)
    expect(backgroundCloseSheetShown).toHaveBeenCalledOnce()
  })

  /** A second mount call mustn't stack a second listener, or one ask would show the sheet twice. */
  it('registers the listener only once', () => {
    initBackgroundCloseSheet()
    initBackgroundCloseSheet()

    expect(onBackgroundCloseAsked).toHaveBeenCalledOnce()
  })

  it('cleanup stops the listener, and a later init registers afresh', async () => {
    initBackgroundCloseSheet()
    cleanupBackgroundCloseSheet()
    await Promise.resolve()

    expect(stop).toHaveBeenCalledOnce()

    initBackgroundCloseSheet()
    expect(onBackgroundCloseAsked).toHaveBeenCalledTimes(2)
  })

  it('cleanup without init does nothing', async () => {
    cleanupBackgroundCloseSheet()
    await Promise.resolve()

    expect(stop).not.toHaveBeenCalled()
  })
})
