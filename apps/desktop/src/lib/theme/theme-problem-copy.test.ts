import { describe, expect, it } from 'vitest'
import { problemMessage } from './theme-problem-copy'

describe('problemMessage', () => {
  it('rounds a contrast ratio down, so a pair just under its target never reads as reaching it', () => {
    const { params } = problemMessage({
      at: null,
      kind: { type: 'lowContrast', pair: 'paneText', ratio: 4.47, minimum: 4.5, keys: ['pane-text'] },
    })
    expect(params.ratioText).toBe('4.4')
    expect(params.minimumText).toBe('4.5')
  })
})
