import { describe, it, expect } from 'vitest'
import { refusalMessage } from './refusal-message'
import type { OpenRuleView } from '#lib/tauri-commands/index.js'

const MUSIC_RULE: OpenRuleView = {
  rule: {
    extensions: ['mp3', 'm4a'],
    app: { bundleId: 'com.apple.Music', path: '/System/Applications/Music.app', displayName: 'Music' },
  },
  resolvedPath: '/System/Applications/Music.app',
  icon: null,
}

describe('refusalMessage', () => {
  it('names the app of the rule that already holds the extension', () => {
    expect(refusalMessage({ kind: 'extensionTaken', extension: 'mp3', ruleIndex: 0 }, [MUSIC_RULE])).toBe(
      '.mp3 already opens with Music in another rule. Take it out of that rule first.',
    )
  })

  it('words it without a name when that rule isn’t in the list it knows', () => {
    expect(refusalMessage({ kind: 'extensionTaken', extension: 'mp3', ruleIndex: 4 }, [MUSIC_RULE])).toBe(
      '.mp3 is already in another rule. Take it out of that rule first.',
    )
  })

  it('quotes an entry that can’t be an extension', () => {
    expect(refusalMessage({ kind: 'badExtension', extension: 'tar.gz' }, [])).toBe(
      '“tar.gz” doesn’t look like a file extension.',
    )
  })

  it('asks for an extension, and says when the list moved underneath', () => {
    expect(refusalMessage({ kind: 'noExtensions' }, [])).toBe('Type at least one extension, like flac.')
    expect(refusalMessage({ kind: 'indexOutOfRange' }, [])).toBe(
      'The rules changed while you were editing. Check the list, then save again.',
    )
  })
})
