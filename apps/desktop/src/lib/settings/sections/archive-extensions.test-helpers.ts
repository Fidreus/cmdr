/**
 * Shared helpers for the `ArchiveExtensionsField.*.test.ts` files: a small in-memory settings store
 * that notifies its listeners, so a save, a reset (a row's ↺), and a change from another window
 * flow back the way they do in the app, plus the type-then-leave gesture.
 *
 * Each test file still declares its own `vi.mock('#lib/settings/settings-store.js', …)` (Vitest
 * hoists mocks per file); its factory returns `fakeSettingsStore.module`.
 */

import { vi } from 'vitest'
import { flushSync } from 'svelte'

function createFakeSettingsStore() {
  const values = new Map<string, unknown>()
  const listeners = new Map<string, Set<(value: unknown) => void>>()
  const defaultOf = (id: string): unknown => {
    if (id.startsWith('behavior.archiveExtensions.')) return []
    if (id === 'behavior.archiveEnter.ooxml') return 'open'
    if (id.startsWith('behavior.archiveEnter.')) return 'ask'
    return undefined
  }
  const read = (id: string): unknown => (values.has(id) ? values.get(id) : defaultOf(id))
  const emit = (id: string): void => {
    for (const listener of listeners.get(id) ?? []) listener(read(id))
  }
  const setSetting = vi.fn((id: string, value: unknown) => {
    values.set(id, value)
    emit(id)
  })
  const resetSetting = vi.fn((id: string) => {
    if (!values.delete(id)) return
    emit(id)
  })
  return {
    values,
    setSetting,
    resetSetting,
    /** What `settings-store.js` exports, for a `vi.mock` factory. */
    module: {
      getSetting: read,
      setSetting,
      resetSetting,
      isModified: (id: string) => values.has(id),
      onSpecificSettingChange: (id: string, listener: (value: unknown) => void) => {
        let set = listeners.get(id)
        if (!set) listeners.set(id, (set = new Set()))
        set.add(listener)
        return () => set.delete(listener)
      },
      onSettingChange: () => () => {},
    },
    reset(): void {
      values.clear()
      listeners.clear()
      setSetting.mockClear()
      resetSetting.mockClear()
    },
  }
}

export const fakeSettingsStore = createFakeSettingsStore()

/** Types `text` as the field's whole value, then leaves the field. */
export function typeAndLeave(field: HTMLTextAreaElement, text: string): void {
  field.value = text
  field.dispatchEvent(new Event('input', { bubbles: true }))
  field.dispatchEvent(new FocusEvent('blur'))
  flushSync()
}
