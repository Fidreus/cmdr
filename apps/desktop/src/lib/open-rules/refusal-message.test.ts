import { describe, it, expect } from 'vitest'
import { refusalIsAboutExtensions, refusalMessage } from './refusal-message'

describe('refusalMessage', () => {
  it('names the extension another rule already holds', () => {
    expect(refusalMessage({ kind: 'extensionTaken', extension: 'mp3', ruleIndex: 0 })).toBe(
      '.mp3 is already in another rule. Take it out of that rule first.',
    )
  })

  it('quotes an entry that can’t be an extension', () => {
    expect(refusalMessage({ kind: 'badExtension', extension: 'tar.gz' })).toBe(
      '“tar.gz” doesn’t look like a file extension.',
    )
  })

  it('asks for an extension, asks for an app, and says when the list moved underneath', () => {
    expect(refusalMessage({ kind: 'noExtensions' })).toBe('Type at least one extension, like flac.')
    expect(refusalMessage({ kind: 'noApp' })).toBe('Choose an app for Open, View, or Edit.')
    expect(refusalMessage({ kind: 'indexOutOfRange' })).toBe(
      'The rules changed while you were editing. Check the list, then save again.',
    )
  })
})

describe('refusalIsAboutExtensions', () => {
  it('ties a refusal to the extensions field only where retyping answers it', () => {
    expect(refusalIsAboutExtensions({ kind: 'noExtensions' })).toBe(true)
    expect(refusalIsAboutExtensions({ kind: 'badExtension', extension: 'tar.gz' })).toBe(true)
    expect(refusalIsAboutExtensions({ kind: 'extensionTaken', extension: 'mp3', ruleIndex: 0 })).toBe(true)
    expect(refusalIsAboutExtensions({ kind: 'noApp' })).toBe(false)
    expect(refusalIsAboutExtensions({ kind: 'indexOutOfRange' })).toBe(false)
  })
})
