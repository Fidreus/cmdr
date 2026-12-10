import { describe, it, expect } from 'vitest'
import {
  CHOOSE_RULE_APP_VALUE,
  appForKey,
  extensionsFieldText,
  formatExtensions,
  parseExtensionsInput,
  ruleAppKey,
  ruleAppOptions,
} from './rule-editor-model'
import type { OpenRuleAppChoice, RuleApp } from '#lib/tauri-commands/index.js'

const MUSIC: RuleApp = { bundleId: 'com.apple.Music', path: '/System/Applications/Music.app', displayName: 'Music' }
const VLC: RuleApp = { bundleId: 'org.videolan.vlc', path: '/Applications/VLC.app', displayName: 'VLC' }
const FOOBAR: RuleApp = { bundleId: null, path: '/Applications/foobar2000.app', displayName: 'foobar2000' }

function choice(app: RuleApp, isDefault = false, icon: string | null = null): OpenRuleAppChoice {
  return { app, icon, isDefault }
}

describe('parseExtensionsInput', () => {
  it.each([
    ['flac, mp3', ['flac', 'mp3']],
    ['.flac .mp3', ['flac', 'mp3']],
    ['*.flac;*.MP3', ['flac', 'mp3']],
    ['  FLAC,,flac  mp3\t', ['flac', 'mp3']],
    ['', []],
    [' , . ', []],
  ])('reads %j as %j', (typed, expected) => {
    expect(parseExtensionsInput(typed)).toEqual(expected)
  })

  // A file's key lowercases ASCII only (`extension_key` in Rust), so `.Ä` files match an `Ä` rule
  // and never an `ä` one. Lowercasing `Ä` here would quietly break a rule the menu saved.
  it('lowercases ASCII only, like the key a file is matched by', () => {
    expect(parseExtensionsInput('ÄB, Flac')).toEqual(['Äb', 'flac'])
  })

  it('keeps what the backend should judge, like a dot inside', () => {
    expect(parseExtensionsInput('tar.gz')).toEqual(['tar.gz'])
  })
})

describe('showing extensions', () => {
  it('lists them with dots for the row', () => {
    expect(formatExtensions(['flac', 'mp3'])).toBe('.flac, .mp3')
  })

  it('starts the field without dots', () => {
    expect(extensionsFieldText(['flac', 'mp3'])).toBe('flac, mp3')
  })
})

describe('ruleAppKey', () => {
  it('prefers the bundle id and falls back to the path', () => {
    expect(ruleAppKey(MUSIC)).toBe('com.apple.Music')
    expect(ruleAppKey(FOOBAR)).toBe('/Applications/foobar2000.app')
  })
})

describe('ruleAppOptions', () => {
  it('puts the default app first, then the rest, then “Choose an app…”', () => {
    const options = ruleAppOptions([choice(VLC), choice(MUSIC, true, 'data:icon')], [], 'Choose an app…')
    expect(options).toEqual([
      { value: 'com.apple.Music', label: 'Music', iconUrl: 'data:icon' },
      { value: 'org.videolan.vlc', label: 'VLC' },
      { value: CHOOSE_RULE_APP_VALUE, label: 'Choose an app…' },
    ])
  })

  it('adds a chosen app the candidates don’t list, once', () => {
    const options = ruleAppOptions([choice(MUSIC)], [FOOBAR, MUSIC], 'Choose')
    expect(options.map((o) => o.value)).toEqual([
      'com.apple.Music',
      '/Applications/foobar2000.app',
      CHOOSE_RULE_APP_VALUE,
    ])
  })
})

describe('appForKey', () => {
  it('finds a candidate, then an extra app, else nothing', () => {
    expect(appForKey('org.videolan.vlc', [choice(VLC)], [FOOBAR])).toBe(VLC)
    expect(appForKey('/Applications/foobar2000.app', [choice(VLC)], [FOOBAR])).toBe(FOOBAR)
    expect(appForKey('com.example.gone', [choice(VLC)], [FOOBAR])).toBeNull()
  })
})
