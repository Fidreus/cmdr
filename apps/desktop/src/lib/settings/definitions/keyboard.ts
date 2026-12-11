/**
 * Keyboard shortcuts section settings (data only). The page is a special section that
 * hand-renders its rows (`../sections/KeyboardShortcutsSection.svelte`), so these never make a
 * sidebar tree node (`SPECIAL_SETTINGS_SECTIONS` in `../settings-registry.ts`).
 */

import type { SettingDefinitionSource } from '../types'

export const keyboardSettings: SettingDefinitionSource[] = [
  {
    // Standard F-keys while Cmdr is the active app, on a Mac whose F-row sends media keys.
    // Rust switches the live mode and puts it back on deactivation, quit, or crash
    // (`src-tauri/src/fkey_mode/`). Off until the person says yes: the one-time prompt
    // (`#lib/function-keys/`) or this switch.
    id: 'keyboard.standardFunctionKeys',
    section: ['Keyboard shortcuts'],
    cardKey: 'settings.keyboard.card.functionKeys',
    labelKey: 'settings.keyboard.standardFunctionKeys.label',
    descriptionKey: 'settings.keyboard.standardFunctionKeys.description',
    keywordsKey: 'settings.keyboard.standardFunctionKeys.keywords',
    terms: ['F1', 'F3', 'F5', 'Fn'],
    type: 'boolean',
    default: false,
    component: 'switch',
    needsCapability: 'standardFunctionKeys',
  },
]
