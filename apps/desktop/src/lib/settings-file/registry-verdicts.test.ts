/** What the registries say about a settings file's values, hostile ones included. */

import { describe, expect, it, onTestFinished, vi } from 'vitest'
import { withPlatform } from '#lib/platform/test-platform.js'
import type { FileSettingValue } from '#lib/ipc/bindings.js'
import { judgeSettings, judgeShortcuts } from './registry-verdicts'

vi.mock('#lib/settings/settings-store.js', async (importActual) => {
  const real = await importActual<typeof import('#lib/settings/settings-store.js')>()
  const held: Record<string, unknown> = { 'theme.mode': 'dark', 'behavior.archiveExtensions.zip': ['+cbz'] }
  return { ...real, getSetting: (id: string) => held[id] }
})

function verdict(id: string, value: FileSettingValue): string {
  return judgeSettings([{ id, value }])[0].verdict
}

function keysVerdict(commandId: string, keys: string[]): string {
  return judgeShortcuts([{ commandId, keys }])[0].verdict
}

describe('settings', () => {
  it('tells a change from what’s in effect already', () => {
    expect(verdict('theme.mode', 'light')).toBe('changes')
    expect(verdict('theme.mode', 'dark')).toBe('same')
    expect(verdict('behavior.archiveExtensions.zip', ['+cbz'])).toBe('same')
    expect(verdict('behavior.archiveExtensions.zip', ['+cbz', '+cbr'])).toBe('changes')
  })

  it('refuses what Settings itself wouldn’t take', () => {
    expect(verdict('theme.mode', 'purple')).toBe('invalid')
    expect(verdict('theme.mode', true)).toBe('invalid')
    expect(verdict('listing.stripedRows', 'yes')).toBe('invalid')
    expect(verdict('network.timeout', 1e12)).toBe('invalid')
    expect(verdict('fileOperations.useTrash', 1)).toBe('invalid')
  })

  it.each(['__proto__', 'constructor', 'toString', 'no.such.setting', ''])('knows no setting called “%s”', (id) => {
    expect(verdict(id, true)).toBe('invalid')
  })
})

describe('the keys that work from any app', () => {
  const binding = 'behavior.fileSystemWatching.globalGoToLatestShortcut.binding'

  it('takes what the recorder writes here, in either order', () => {
    onTestFinished(withPlatform('macos'))
    expect(verdict(binding, '⌃⌥⌘J')).toBe('changes')
    expect(verdict(binding, '⌘⌃⌥J')).toBe('changes')
  })

  it.each(['', 'J', '⌘', '⇧J', '⌘rm -rf', 'Ctrl+Alt+J', '⌘Ctrl+J'])('refuses “%s” on the Mac', (combo) => {
    onTestFinished(withPlatform('macos'))
    expect(verdict(binding, combo)).toBe('invalid')
  })

  it('refuses Mac glyphs and a bare key off the Mac', () => {
    onTestFinished(withPlatform('linux'))
    expect(verdict(binding, 'Ctrl+Alt+Super+K')).toBe('changes')
    for (const combo of ['⌃⌥⌘J', 'K', 'Shift+K', 'Ctrl+Alt']) expect(verdict(binding, combo)).toBe('invalid')
  })
})

describe('shortcuts', () => {
  it('takes keys a press here can produce', () => {
    onTestFinished(withPlatform('macos'))
    expect(keysVerdict('nav.goToPath', ['⌘⇧J'])).toBe('changes')
    expect(keysVerdict('nav.goToPath', ['⌘⌥F5', '⌃PageUp'])).toBe('changes')
    expect(keysVerdict('nav.goToPath', [])).toBe('changes')
  })

  it.each([
    ['another OS’s keys', ['Ctrl+J']],
    ['a modifier alone', ['⌘']],
    ['text that’s no key', ['⌘rm -rf']],
    ['modifiers out of order', ['⇧⌘J']],
    ['an empty one', ['']],
    ['the same one twice', ['⌘J', '⌘J']],
    ['a bare letter, which typing takes first', ['J']],
  ])('refuses %s', (_, keys) => {
    onTestFinished(withPlatform('macos'))
    expect(keysVerdict('nav.goToPath', keys)).toBe('invalid')
  })

  it('refuses Mac glyphs off the Mac', () => {
    onTestFinished(withPlatform('windows'))
    expect(keysVerdict('nav.goToPath', ['Ctrl+Shift+J'])).toBe('changes')
    expect(keysVerdict('nav.goToPath', ['⌘J'])).toBe('invalid')
  })

  it('knows no made-up command, and leaves the app menu’s and the fixed keys alone', () => {
    onTestFinished(withPlatform('macos'))
    for (const id of ['__proto__', 'made.up', 'app.hide', 'queue.cursorUp']) {
      expect(keysVerdict(id, ['⌘J'])).toBe('invalid')
    }
  })
})
