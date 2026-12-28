/**
 * The words of the settings file dialog, worked out from the backend's typed summary and refusals.
 * Pure, so each case is tested without mounting anything.
 */

import type {
  FileSetting,
  FileShortcut,
  SettingsFileError,
  SettingsImportSummary,
  SetYourself,
  SettingsSkippedItem,
} from '#lib/tauri-commands/index.js'
import { commands } from '#lib/commands/command-registry.js'
// eslint-disable-next-line cmdr/no-raw-shortcut-text -- the keys a file brings, which no command has yet, so no chip can show them
import { toDisplayShortcut } from '#lib/shortcuts/index.js'
import { getSettingDefinition } from '#lib/settings/settings-registry.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { formatInteger, getNumberFormatter } from '#lib/intl/number-format.js'
import { formatUnitList } from '#lib/intl/list-format.js'
import { formatDurationSetting } from '#lib/settings/duration-setting.js'
import { formatByteSize } from '#lib/units/index.js'
import type { AppNames } from './app-names'

/** One titled list of the summary. */
export interface SummaryGroup {
  title: string
  items: string[]
  /** Says where something leads, so it's never folded away. */
  alwaysOpen?: boolean
}

/** The longest list that shows without a click, so the summary fits on one screen. */
const SHORT_LIST = 3

/** Whether a list starts unfolded: a short one, one that says where something leads, or the only one. */
export function startsOpen(group: SummaryGroup, groupCount: number): boolean {
  return group.alwaysOpen === true || group.items.length <= SHORT_LIST || groupCount === 1
}

/** A list's title with how much is in it, so a folded one still says something. */
export function countedTitle({ title, items }: SummaryGroup, more = 0): string {
  return tString('settings.settingsFile.review.counted', { title, countText: formatInteger(items.length + more) })
}

/** A setting as Settings calls it. */
function settingName(id: string): string {
  const label = getSettingDefinition(id)?.label
  return label === undefined || label === '' ? id : label
}

function commandName(id: string): string {
  return commands.find((command) => command.id === id)?.name ?? id
}

function optionOf(id: string, value: FileSetting['value']) {
  return getSettingDefinition(id)?.constraints?.options?.find((candidate) => candidate.value === value)
}

/** A value as Settings shows it: an option by its name, a time with its unit, the rest as it is. */
function valueText(id: string, value: FileSetting['value']): string {
  const definition = getSettingDefinition(id)
  const option = optionOf(id, value)
  if (option !== undefined) return option.label
  if (typeof value === 'number') {
    if (definition?.type === 'duration') return formatDurationSetting(value)
    if (id === 'appearance.textSize') return getNumberFormatter({ style: 'percent' }).format(value / 100)
    return getNumberFormatter({ maximumFractionDigits: 2 }).format(value)
  }
  return Array.isArray(value) ? formatUnitList(value) : String(value)
}

function settingChange({ id, value }: FileSetting): string {
  const name = settingName(id)
  if (typeof value === 'boolean') {
    return value
      ? tString('settings.settingsFile.review.on', { name })
      : tString('settings.settingsFile.review.off', { name })
  }
  return tString('settings.settingsFile.review.value', { name, value: valueText(id, value) })
}

function shortcutChange({ commandId, keys }: FileShortcut): string {
  const name = commandName(commandId)
  return keys.length === 0
    ? tString('settings.settingsFile.review.noKey', { name })
    : tString('settings.settingsFile.review.value', { name, value: formatUnitList(keys.map(toDisplayShortcut)) })
}

/** What the import adds or changes, leaving out what it doesn't touch. */
export function changeGroups(summary: SettingsImportSummary): SummaryGroup[] {
  const letters =
    summary.letters === 0
      ? []
      : [
          tString('settings.settingsFile.review.letters', {
            count: summary.letters,
            countText: formatInteger(summary.letters),
          }),
        ]
  const groups: SummaryGroup[] = [
    { title: tString('settings.settingsFile.review.settings'), items: summary.settings.map(settingChange) },
    { title: tString('settings.settingsFile.review.shortcuts'), items: summary.shortcuts.map(shortcutChange) },
    { title: tString('settings.settingsFile.review.favorites'), items: [...summary.favorites, ...letters] },
    { title: tString('settings.settingsFile.review.servers'), items: summary.servers, alwaysOpen: true },
    { title: tString('settings.settingsFile.review.presets'), items: summary.presets },
    { title: tString('settings.settingsFile.review.themes'), items: summary.themes },
  ]
  return groups.filter((group) => group.items.length > 0)
}

/** Whether a value reads as a word or two. A list, or free text like a path or an AI setup, doesn't. */
function hasShortValue(id: string, value: FileSetting['value']): boolean {
  return typeof value !== 'object' && (typeof value !== 'string' || optionOf(id, value) !== undefined)
}

function setYourselfText(item: SetYourself, appNames: AppNames): string {
  switch (item.type) {
    case 'setting': {
      const app = appNames[item.id]
      if (app !== undefined) {
        return tString('settings.settingsFile.review.value', { name: settingName(item.id), value: app })
      }
      return hasShortValue(item.id, item.value) ? settingChange(item) : settingName(item.id)
    }
    case 'openRules':
      return tString('settings.settingsFile.setYourself.openRules', { countText: formatInteger(item.count) })
    case 'sendToApps':
      return tString('settings.settingsFile.setYourself.sendToApps', { countText: formatInteger(item.count) })
    case 'keyFile':
      return tString('settings.settingsFile.setYourself.keyFile', { server: item.server })
  }
}

export function setYourselfItems(summary: SettingsImportSummary, appNames: AppNames): string[] {
  return summary.setYourself.map((item) => setYourselfText(item, appNames))
}

function skippedText({ name, reason }: SettingsSkippedItem): string {
  const known = settingName(name)
  switch (reason) {
    case 'unknown':
      return tString('settings.settingsFile.skipped.unknown', { name })
    case 'notImported':
      return tString('settings.settingsFile.skipped.notImported', { name: known })
    case 'invalid':
      return tString('settings.settingsFile.skipped.invalid', { name: known })
    case 'otherSystem':
      return tString('settings.settingsFile.skipped.otherSystem', { name: known })
    case 'managed':
      return tString('settings.settingsFile.skipped.managed', { name: known })
  }
}

export function skippedItems(summary: SettingsImportSummary): string[] {
  const items = summary.skipped.map(skippedText)
  if (summary.moreSkipped > 0) {
    const countText = formatInteger(summary.moreSkipped)
    items.push(tString('settings.settingsFile.skipped.more', { count: summary.moreSkipped, countText }))
  }
  return items
}

const PROBLEMS = {
  unreadable: 'settings.settingsFile.problem.unreadable',
  notAFile: 'settings.settingsFile.problem.notASettingsFile',
  notASettingsFile: 'settings.settingsFile.problem.notASettingsFile',
  timedOut: 'settings.settingsFile.problem.timedOut',
  malformed: 'settings.settingsFile.problem.malformed',
  newerFormat: 'settings.settingsFile.problem.newerFormat',
  notWritten: 'settings.settingsFile.problem.notWritten',
  outdated: 'settings.settingsFile.problem.outdated',
  changed: 'settings.settingsFile.problem.outdated',
  busy: 'settings.settingsFile.problem.busy',
  notReady: 'settings.settingsFile.problem.notReady',
  noBackup: 'settings.settingsFile.problem.noBackup',
  undone: 'settings.settingsFile.problem.undone',
  notUndone: 'settings.settingsFile.problem.notUndone',
} as const satisfies Record<Exclude<SettingsFileError['type'], 'tooLarge'>, MessageKey>

/** Why an export or an import didn't happen, and what to do about it. */
export function problemText(problem: SettingsFileError): string {
  return problem.type === 'tooLarge'
    ? tString('settings.settingsFile.problem.tooLarge', { sizeText: formatByteSize(problem.maxBytes) })
    : tString(PROBLEMS[problem.type])
}
