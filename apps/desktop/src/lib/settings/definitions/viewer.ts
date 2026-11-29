/**
 * Viewer section settings (data only). Logic lives in `../settings-registry.ts`,
 * which concatenates this array into the full registry in section order.
 */

import type { SettingDefinitionSource } from '../types'

/**
 * Whether the compare window opens in the aligned layout ("Align changes") rather than the
 * connected one. The single source of the default: the registry entry below and the compare
 * window's fallback both read it.
 */
export const COMPARE_ALIGN_CHANGES_DEFAULT = false

export const viewerSettings: SettingDefinitionSource[] = [
  // ========================================================================
  // Viewer
  // ========================================================================
  {
    id: 'viewer.wordWrap',
    mcpAskFree: true,
    section: ['Viewer'],
    labelKey: 'settings.viewer.wordWrap.label',
    keywordsKey: 'settings.viewer.wordWrap.keywords',
    type: 'boolean',
    default: false,
    component: 'switch',
  },
  {
    id: 'viewer.showTextCursor',
    mcpAskFree: true,
    section: ['Viewer'],
    labelKey: 'settings.viewer.showTextCursor.label',
    descriptionKey: 'settings.viewer.showTextCursor.description',
    descriptionInTip: true,
    keywordsKey: 'settings.viewer.showTextCursor.keywords',
    type: 'boolean',
    // Off by design: the viewer is for looking at a file, not editing one, so a
    // blinking bar would be noise for most people. The setting is here for those
    // who expect an editor.
    default: false,
    component: 'switch',
  },
  {
    id: 'compare.alignChanges',
    section: ['Viewer'],
    labelKey: 'settings.compare.alignChanges.label',
    descriptionKey: 'settings.compare.alignChanges.description',
    keywordsKey: 'settings.compare.alignChanges.keywords',
    type: 'boolean',
    default: COMPARE_ALIGN_CHANGES_DEFAULT,
    component: 'switch',
  },
]
