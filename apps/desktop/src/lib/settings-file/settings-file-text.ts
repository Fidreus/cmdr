/**
 * The words of the settings file dialog, worked out from the backend's typed summary and refusals.
 * Pure, so each case is tested without mounting anything.
 */

import type {
  SettingsFileError,
  SettingsImportSummary,
  SetYourself,
  SettingsSkippedItem,
} from '#lib/tauri-commands/index.js'
import { commands } from '#lib/commands/command-registry.js'
import { getSettingDefinition } from '#lib/settings/settings-registry.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { formatInteger } from '#lib/intl/number-format.js'
import { formatByteSize } from '#lib/units/index.js'

/** One titled list of the summary. */
export interface SummaryGroup {
  title: string
  items: string[]
}

/** A setting as Settings calls it. */
function settingName(id: string): string {
  const label = getSettingDefinition(id)?.label
  return label === undefined || label === '' ? id : label
}

function commandName(id: string): string {
  return commands.find((command) => command.id === id)?.name ?? id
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
    { title: tString('settings.settingsFile.review.settings'), items: summary.settings.map(settingName) },
    { title: tString('settings.settingsFile.review.shortcuts'), items: summary.shortcuts.map(commandName) },
    { title: tString('settings.settingsFile.review.favorites'), items: [...summary.favorites, ...letters] },
    { title: tString('settings.settingsFile.review.servers'), items: summary.servers },
    { title: tString('settings.settingsFile.review.presets'), items: summary.presets },
    { title: tString('settings.settingsFile.review.themes'), items: summary.themes },
  ]
  return groups.filter((group) => group.items.length > 0)
}

function setYourselfText(item: SetYourself): string {
  switch (item.type) {
    case 'setting':
      return settingName(item.id)
    case 'openRules':
      return tString('settings.settingsFile.setYourself.openRules', { countText: formatInteger(item.count) })
    case 'sendToApps':
      return tString('settings.settingsFile.setYourself.sendToApps', { countText: formatInteger(item.count) })
    case 'keyFile':
      return tString('settings.settingsFile.setYourself.keyFile', { server: item.server })
  }
}

export function setYourselfItems(summary: SettingsImportSummary): string[] {
  return summary.setYourself.map(setYourselfText)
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

/** Why an export or an import didn't happen, and what to do about it. */
export function problemText(problem: SettingsFileError): string {
  switch (problem.type) {
    case 'unreadable':
      return tString('settings.settingsFile.problem.unreadable')
    case 'notAFile':
    case 'notASettingsFile':
      return tString('settings.settingsFile.problem.notASettingsFile')
    case 'tooLarge':
      return tString('settings.settingsFile.problem.tooLarge', { sizeText: formatByteSize(problem.maxBytes) })
    case 'timedOut':
      return tString('settings.settingsFile.problem.timedOut')
    case 'malformed':
      return tString('settings.settingsFile.problem.malformed')
    case 'newerFormat':
      return tString('settings.settingsFile.problem.newerFormat')
    case 'notWritten':
      return tString('settings.settingsFile.problem.notWritten')
    case 'outdated':
    case 'changed':
      return tString('settings.settingsFile.problem.outdated')
    case 'busy':
      return tString('settings.settingsFile.problem.busy')
    case 'notReady':
      return tString('settings.settingsFile.problem.notReady')
    case 'noBackup':
      return tString('settings.settingsFile.problem.noBackup')
    case 'undone':
      return tString('settings.settingsFile.problem.undone')
    case 'notUndone':
      return tString('settings.settingsFile.problem.notUndone')
  }
}
