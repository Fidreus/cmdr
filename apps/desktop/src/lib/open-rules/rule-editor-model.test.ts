import { describe, it, expect } from 'vitest'
import {
  CHOOSE_RULE_APP_VALUE,
  NO_RULE_APP_VALUE,
  appForKey,
  extensionsFieldText,
  formatExtensions,
  missingRuleApps,
  parseExtensionsInput,
  ruleAppKey,
  ruleAppOptions,
  ruleApps,
  sameRule,
} from './rule-editor-model'
import type { OpenRule, OpenRuleAppChoice, OpenRuleView, RuleApp } from '#lib/tauri-commands/index.js'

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

describe('a rule’s apps', () => {
  const found = (icon: string | null): { resolvedPath: string; icon: string | null } => ({
    resolvedPath: '/Applications/Example.app',
    icon,
  })
  const gone = { resolvedPath: null, icon: null }

  it('lists the roles that have an app, Open first, with their icons', () => {
    const view: OpenRuleView = {
      rule: { extensions: ['md'], open: MUSIC, view: null, edit: VLC },
      open: found('data:icon'),
      view: null,
      edit: gone,
    }
    expect(ruleApps(view)).toEqual([
      { role: 'open', app: MUSIC, icon: 'data:icon' },
      { role: 'edit', app: VLC, icon: null },
    ])
    expect(missingRuleApps(view)).toEqual([VLC])
  })

  it('names a missing app once, however many roles it has', () => {
    const view: OpenRuleView = {
      rule: { extensions: ['md'], open: FOOBAR, view: FOOBAR, edit: VLC },
      open: gone,
      view: gone,
      edit: gone,
    }
    expect(missingRuleApps(view)).toEqual([FOOBAR, VLC])
  })
})

describe('sameRule', () => {
  const rule: OpenRule = { extensions: ['flac', 'ape'], open: MUSIC, view: null, edit: VLC }

  it('takes the same extensions in the same order and the same app for every role', () => {
    expect(sameRule(rule, structuredClone(rule))).toBe(true)
    expect(sameRule(rule, { ...rule, extensions: ['ape', 'flac'] })).toBe(false)
    expect(sameRule(rule, { ...rule, open: FOOBAR })).toBe(false)
    expect(sameRule(rule, { ...rule, view: VLC })).toBe(false)
    expect(sameRule(rule, { ...rule, edit: null })).toBe(false)
  })
})

describe('ruleAppOptions', () => {
  const LABELS = { noApp: 'Same as Open', chooseApp: 'Choose an app…' }

  it('starts with the row that names no app, then under a line the default app, the rest, and the picker', () => {
    const options = ruleAppOptions([choice(VLC), choice(MUSIC, true, 'data:icon')], null, LABELS)
    expect(options).toEqual([
      { value: NO_RULE_APP_VALUE, label: 'Same as Open' },
      { value: 'com.apple.Music', label: 'Music', iconUrl: 'data:icon', separatorBefore: true },
      { value: 'org.videolan.vlc', label: 'VLC' },
      { value: CHOOSE_RULE_APP_VALUE, label: 'Choose an app…' },
    ])
  })

  it('draws the line above the picker when no app is known yet', () => {
    expect(ruleAppOptions([], null, LABELS)).toEqual([
      { value: NO_RULE_APP_VALUE, label: 'Same as Open' },
      { value: CHOOSE_RULE_APP_VALUE, label: 'Choose an app…', separatorBefore: true },
    ])
  })

  it('adds a chosen app the candidates don’t list with its icon, and never lists one twice', () => {
    const extra = ruleAppOptions([choice(MUSIC)], { app: FOOBAR, icon: 'data:foobar' }, LABELS)
    expect(extra.map((o) => o.value)).toEqual([
      NO_RULE_APP_VALUE,
      'com.apple.Music',
      '/Applications/foobar2000.app',
      CHOOSE_RULE_APP_VALUE,
    ])
    expect(extra[2].iconUrl).toBe('data:foobar')
    expect(ruleAppOptions([choice(MUSIC)], { app: MUSIC, icon: null }, LABELS)).toHaveLength(3)
  })
})

describe('appForKey', () => {
  it('finds a candidate, then the extra app, else nothing', () => {
    const extra = { app: FOOBAR, icon: null }
    expect(appForKey('org.videolan.vlc', [choice(VLC)], extra)?.app).toBe(VLC)
    expect(appForKey('/Applications/foobar2000.app', [choice(VLC)], extra)?.app).toBe(FOOBAR)
    expect(appForKey('com.example.gone', [choice(VLC)], extra)).toBeNull()
  })
})
