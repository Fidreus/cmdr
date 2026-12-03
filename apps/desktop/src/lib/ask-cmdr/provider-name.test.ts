/**
 * The provider name Ask Cmdr's copy puts in a sentence: the settings section's "uses {provider}"
 * and the status corner's refusal notice say the same name for the same setup.
 */

import { describe, expect, it } from 'vitest'
import { askCmdrProviderName } from './provider-name'

/** `ai.cloudProviderConfigs` as stored: a JSON object keyed by provider id. */
function configs(baseUrl: string): string {
  return JSON.stringify({ custom: { baseUrl, model: 'gpt-oss-20b' }, openai: { baseUrl, model: 'gpt-5' } })
}

describe('askCmdrProviderName', () => {
  it('names a cloud preset by its brand', () => {
    expect(askCmdrProviderName('cloud', 'anthropic', '{}')).toBe('Anthropic')
  })

  it('falls back to the provider option label for an unknown preset and for the local model', () => {
    expect(askCmdrProviderName('cloud', 'not-a-preset', '{}')).toBe('Cloud AI')
    expect(askCmdrProviderName('local', 'anthropic', '{}')).toBe('Local LLM')
  })

  it('names a custom endpoint by its host, which says more than "Custom"', () => {
    expect(askCmdrProviderName('cloud', 'custom', configs('https://litellm.example.com/v1'))).toBe(
      'litellm.example.com',
    )
    expect(askCmdrProviderName('cloud', 'custom', configs('http://localhost:11434/v1'))).toBe('localhost')
  })

  it('keeps the "Custom" label for a custom endpoint without a parseable host', () => {
    expect(askCmdrProviderName('cloud', 'custom', configs(''))).toBe('Custom')
    expect(askCmdrProviderName('cloud', 'custom', configs('not a url'))).toBe('Custom')
    expect(askCmdrProviderName('cloud', 'custom', '{}')).toBe('Custom')
  })

  it('names a preset by its brand whatever its base URL', () => {
    expect(askCmdrProviderName('cloud', 'openai', configs('https://litellm.example.com/v1'))).toBe('OpenAI')
  })
})
