/**
 * Viewer section settings (data only). Logic lives in `../settings-registry.ts`,
 * which concatenates this array into the full registry in section order.
 */

import type { SettingDefinitionSource } from '../types'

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
    // The viewer search bar's `Aa` toggle, remembered so it isn't reset on every open. Hidden:
    // the toggle itself is its only control (`routes/viewer/viewer-search.svelte.ts`).
    id: 'viewer.searchCaseSensitive',
    kind: 'state',
    section: ['Viewer'],
    labelKey: 'settings.viewer.searchCaseSensitive.label',
    type: 'boolean',
    default: true,
    component: 'switch',
    hidden: true,
  },
  // The compare window's four title-bar toggles (`routes/compare/compare-prefs.ts`), remembered so the
  // next compare opens the way the last one was left. Hidden: each chip is its only control. All off
  // by default: nothing ignored, equal runs folded, the connected (IntelliJ-style) layout.
  {
    id: 'compare.ignoreWhitespace',
    kind: 'state',
    section: ['Viewer'],
    labelKey: 'settings.compare.ignoreWhitespace.label',
    type: 'boolean',
    default: false,
    component: 'switch',
    hidden: true,
  },
  {
    id: 'compare.ignoreLineEndings',
    kind: 'state',
    section: ['Viewer'],
    labelKey: 'settings.compare.ignoreLineEndings.label',
    type: 'boolean',
    default: false,
    component: 'switch',
    hidden: true,
  },
  {
    id: 'compare.showAllLines',
    kind: 'state',
    section: ['Viewer'],
    labelKey: 'settings.compare.showAllLines.label',
    type: 'boolean',
    default: false,
    component: 'switch',
    hidden: true,
  },
  {
    id: 'compare.alignChanges',
    kind: 'state',
    section: ['Viewer'],
    labelKey: 'settings.compare.alignChanges.label',
    type: 'boolean',
    default: false,
    component: 'switch',
    hidden: true,
  },
]
