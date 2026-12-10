import { describe, expect, it, vi } from 'vitest'
import { problemMessage } from './theme-problem-copy'

// The person's size setting is binary: the cap still reads in the decimal base it was built in.
vi.mock('#lib/settings/reactive-settings.svelte.js', () => ({ getFileSizeFormat: () => 'binary' }))

describe('problemMessage', () => {
  it('names the size cap as a round decimal amount, whatever the size setting', () => {
    const { params } = problemMessage({ at: null, kind: { type: 'tooLarge', maxBytes: 256_000 } })
    expect(params.sizeText).toBe('256 kB')
  })

  it('rounds a contrast ratio down, so a pair just under its target never reads as reaching it', () => {
    const { params } = problemMessage({
      at: null,
      kind: { type: 'lowContrast', pair: 'paneText', ratio: 4.47, minimum: 4.5, keys: ['pane-text'] },
    })
    expect(params.ratioText).toBe('4.4')
    expect(params.minimumText).toBe('4.5')
  })
})
