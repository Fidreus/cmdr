import { describe, it, expect } from 'vitest'
import { rejectPendingSuggestions, suggestionLeakReport } from './suggestion-leak.js'

describe('suggestionLeakReport', () => {
  it('reports nothing when no suggestion is pending', () => {
    expect(suggestionLeakReport([])).toBeNull()
  })

  it('names each group a test left pending', () => {
    // The real leak (#1596): `ask-cmdr-wake.spec.ts`'s staging test left its group waiting, and
    // the badge it raised covered the main-menu button for the menu-bar specs after it.
    const report = suggestionLeakReport([
      { groupId: 7, displayName: 'Old installers' },
      { groupId: 8, displayName: 'Invoices' },
    ])
    expect(report).toContain('2 AI suggestion group(s) pending')
    expect(report).toContain('"Old installers", "Invoices"')
  })

  it('reports nothing when the list could not be read, so the guard never masks the real failure', () => {
    expect(suggestionLeakReport(null)).toBeNull()
    expect(suggestionLeakReport(undefined)).toBeNull()
    expect(suggestionLeakReport({})).toBeNull()
  })
})

describe('rejectPendingSuggestions', () => {
  it('rejects every pending group by id', async () => {
    const calls: string[] = []
    const page = {
      evaluate: (js: string): Promise<unknown> => {
        calls.push(js)
        return Promise.resolve(
          calls.length === 1
            ? [
                { groupId: 3, displayName: 'a' },
                { groupId: 4, displayName: 'b' },
              ]
            : undefined,
        )
      },
    }
    const pending = await rejectPendingSuggestions(page as Parameters<typeof rejectPendingSuggestions>[0])
    expect(pending?.map((g) => g.groupId)).toEqual([3, 4])
    expect(calls.slice(1)).toEqual([
      `window.__TAURI_INTERNALS__.invoke('suggested_ops_reject', { groupId: 3 })`,
      `window.__TAURI_INTERNALS__.invoke('suggested_ops_reject', { groupId: 4 })`,
    ])
  })

  it('rejects nothing when the list could not be read', async () => {
    const calls: string[] = []
    const page = {
      evaluate: (js: string): Promise<unknown> => {
        calls.push(js)
        return Promise.resolve(null)
      },
    }
    expect(await rejectPendingSuggestions(page as Parameters<typeof rejectPendingSuggestions>[0])).toBeNull()
    expect(calls).toHaveLength(1)
  })
})
