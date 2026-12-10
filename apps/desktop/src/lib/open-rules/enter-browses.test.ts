/**
 * Which of a rule's extensions Enter browses inside, so the rule toast and the Settings card can
 * say the rule reaches Open in app there, not Enter.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest'

const m = vi.hoisted(() => {
  const settings: Record<string, unknown> = {}
  return { settings, firstKey: vi.fn<() => string | undefined>() }
})
vi.mock('#lib/settings/index.js', () => ({ getSetting: (id: string) => m.settings[id] }))
vi.mock('#lib/shortcuts/reactive-shortcuts.svelte.js', () => ({ shortcutAsText: m.firstKey }))

import { enterBrowsesExtension, extensionsEnterBrowses, openInAppShortcut } from './enter-browses'

beforeEach(() => {
  m.settings = {
    'behavior.archiveEnter.zip': 'browse',
    'behavior.archiveEnter.ooxml': 'open',
    'behavior.archiveEnter.bundle': 'ask',
  }
})

describe('extensionsEnterBrowses', () => {
  it('keeps the extensions Enter browses inside, in the rule’s order', () => {
    expect(extensionsEnterBrowses(['flac', 'zip', 'cbz', '7z'], { zip: 'browse', ooxml: 'open' })).toEqual([
      'zip',
      '7z',
    ])
  })

  it('keeps none where Enter asks or opens', () => {
    expect(extensionsEnterBrowses(['zip', 'cbz'], { zip: 'ask', ooxml: 'open' })).toEqual([])
  })
})

describe('enterBrowsesExtension', () => {
  it('reads today’s Enter setting', () => {
    expect(enterBrowsesExtension('zip')).toBe(true)
    expect(enterBrowsesExtension('docx')).toBe(false)
    m.settings['behavior.archiveEnter.ooxml'] = 'browse'
    expect(enterBrowsesExtension('docx')).toBe(true)
  })
})

describe('openInAppShortcut', () => {
  it('reads Open in app’s live key, for a toast', () => {
    m.firstKey.mockReturnValue('⇧⏎')
    expect(openInAppShortcut()).toBe('⇧⏎')
    expect(m.firstKey).toHaveBeenCalledWith('nav.openInDefaultApp', 'toast')
  })
})
