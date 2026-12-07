/**
 * The one deep link back to the open-with rules card.
 *
 * The section path and the anchor are the load-bearing part: the card renders that id, and a
 * drift here lands the reader in Settings with nothing scrolled into view.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'

const mocks = vi.hoisted(() => ({
  openSettingsWindow: vi.fn(),
  warn: vi.fn(),
}))

vi.mock('#lib/settings/settings-window.js', () => ({ openSettingsWindow: mocks.openSettingsWindow }))
vi.mock('#lib/logging/logger.js', () => ({
  getAppLogger: () => ({ warn: mocks.warn, info: vi.fn(), debug: vi.fn(), error: vi.fn() }),
}))

import { OPEN_RULES_ANCHOR_ID, openSettingsToOpenRules } from './open-rules-settings-link'

beforeEach(() => {
  vi.clearAllMocks()
  mocks.openSettingsWindow.mockResolvedValue(undefined)
})

describe('openSettingsToOpenRules', () => {
  it('lands on the rules card under the surface that asked', async () => {
    await openSettingsToOpenRules('open-rules-toast')

    expect(mocks.openSettingsWindow).toHaveBeenCalledWith(
      'open-rules-toast',
      ['Behavior', 'Navigation & file ops'],
      OPEN_RULES_ANCHOR_ID,
    )
  })

  /** The caller is a toast button, so a window that won't open is a log line, ❌ never a throw. */
  it('swallows a window that will not open', async () => {
    mocks.openSettingsWindow.mockRejectedValue(new Error('no window'))

    await expect(openSettingsToOpenRules('open-rules-toast')).resolves.toBeUndefined()
    expect(mocks.warn).toHaveBeenCalledOnce()
  })
})
