/**
 * The provider name Ask Cmdr's copy puts in a sentence: the settings section's "uses {provider}"
 * and the status corner's refusal notice say the same name for the same setup.
 */

import { describe, expect, it } from 'vitest'
import { askCmdrProviderName } from './provider-name'

describe('askCmdrProviderName', () => {
  it('names a cloud preset by its brand', () => {
    expect(askCmdrProviderName('cloud', 'anthropic')).toBe('Anthropic')
  })

  it('falls back to the provider option label for an unknown preset and for the local model', () => {
    expect(askCmdrProviderName('cloud', 'not-a-preset')).toBe('Cloud AI')
    expect(askCmdrProviderName('local', 'anthropic')).toBe('Local LLM')
  })
})
