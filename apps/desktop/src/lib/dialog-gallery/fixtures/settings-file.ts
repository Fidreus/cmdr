import type { SettingsImportSummary } from '#lib/tauri-commands/index.js'
import type { SettingsFileView } from '#lib/settings-file/settings-file-flow.svelte.js'

/**
 * Fixtures for `settings-file` (`#lib/settings-file/SettingsFileDialog.svelte`), the one dialog of
 * "Export settings" and "Import settings". Prop-driven: every state is a `SettingsFileView`.
 */
export interface SettingsFileFixture {
  view: SettingsFileView
}

const BACKUP = '/Users/someone/Library/Application Support/com.veszelovszki.cmdr/settings-backups/2026-12-28_10-00-00'

const EMPTY: SettingsImportSummary = {
  token: 'gallery',
  settings: [],
  shortcuts: [],
  favorites: [],
  letters: 0,
  servers: [],
  presets: [],
  themes: [],
  alreadyHere: 0,
  setYourself: [],
  skipped: [],
  moreSkipped: 0,
  backupFolder: BACKUP,
}

const FULL: SettingsImportSummary = {
  ...EMPTY,
  settings: [
    { id: 'theme.mode', value: 'dark' },
    { id: 'listing.stripedRows', value: true },
    { id: 'appearance.textSize', value: 125 },
    { id: 'network.timeout', value: 45_000 },
    { id: 'listing.showTags', value: false },
  ],
  shortcuts: [
    { commandId: 'file.copy', keys: ['F5', 'F15'] },
    { commandId: 'nav.goToPath', keys: [] },
  ],
  favorites: ['Projects (/Users/someone/Projects)', 'Photos (sftp://test_user_1@testnas.local:22/photos)'],
  letters: 2,
  servers: [
    'Backup (sftp://test_user_1@testnas.local:22)',
    'smb://testnas.local/public',
    'https://dav.example.test/files',
    'nfs://testnas.local/Public',
  ],
  presets: ['Dates first'],
  themes: ['blue.toml'],
  alreadyHere: 3,
  setYourself: [
    { type: 'setting', id: 'fileOperations.useTrash', value: false },
    { type: 'setting', id: 'behavior.textEditorApp', value: '/Applications/TextEdit.app' },
    { type: 'openRules', count: 3 },
    { type: 'sendToApps', count: 2 },
    { type: 'keyFile', server: 'Backup (sftp://test_user_1@testnas.local:22)' },
  ],
  skipped: [
    { name: 'listing.futureSetting', reason: 'unknown' },
    { name: 'analytics.email', reason: 'notImported' },
    { name: 'listing.sizeUnit', reason: 'invalid' },
    { name: 'shortcuts', reason: 'otherSystem' },
    { name: 'updates.autoCheck', reason: 'managed' },
  ],
  moreSkipped: 12,
}

export const settingsFileFixtures: Record<string, SettingsFileFixture | undefined> = {
  review: {
    view: { kind: 'review', summary: FULL, appNames: { 'behavior.textEditorApp': 'TextEdit' }, applying: false },
  },
  reviewSmall: {
    view: {
      kind: 'review',
      summary: { ...EMPTY, settings: [{ id: 'theme.mode', value: 'dark' }] },
      appNames: {},
      applying: false,
    },
  },
  nothing: { view: { kind: 'review', summary: { ...EMPTY, alreadyHere: 14 }, appNames: {}, applying: false } },
  applying: {
    view: { kind: 'review', summary: FULL, appNames: { 'behavior.textEditorApp': 'TextEdit' }, applying: true },
  },
  imported: { view: { kind: 'imported', backupFolder: BACKUP, newServers: false } },
  importedServers: { view: { kind: 'imported', backupFolder: BACKUP, newServers: true } },
  exported: {
    view: { kind: 'exported', path: '/Users/someone/Documents/cmdr-settings-2026-12-28.json', themesLeftOut: [] },
  },
  exportedThemesLeftOut: {
    view: {
      kind: 'exported',
      path: '/Users/someone/Documents/cmdr-settings-2026-12-28.json',
      themesLeftOut: ['huge.toml', 'unreadable.toml'],
    },
  },
  problemFile: { view: { kind: 'problem', during: 'import', problem: { type: 'notASettingsFile' } } },
  problemUndone: { view: { kind: 'problem', during: 'import', problem: { type: 'undone' } } },
  problemNotUndone: { view: { kind: 'problem', during: 'import', problem: { type: 'notUndone' } } },
}
