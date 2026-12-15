import { describe, it, expect, beforeEach } from 'vitest'
import { mount, tick, unmount } from 'svelte'

import ViewerSearchBar from './ViewerSearchBar.svelte'

beforeEach(() => {
  document.body.innerHTML = ''
})

/** A byte search with just what the bar reads, the query and field kept as plain fields. */
function byteSearch(hexInput: boolean) {
  const fake = {
    kind: 'bytes' as const,
    searchVisible: true,
    searchQuery: '',
    hexInput,
    placeholder: '50 4B 03 04',
    searchMatches: [] as number[],
    matches: null,
    currentMatchIndex: -1,
    searchStatus: 'idle' as const,
    searchError: null,
    searchProgress: 0,
    searchLimitReached: false,
    caseSensitive: false,
    searchInputRef: undefined as HTMLInputElement | undefined,
    openSearch: () => {},
    closeSearch: () => {},
    stopSearch: () => {},
    toggleHexInput: () => {},
    toggleCaseSensitive: () => {},
    findNext: () => {},
    findPrev: () => {},
    runDebounceEffect: () => {},
    destroy: () => {},
  }
  return fake
}

async function mountBar(search: ReturnType<typeof byteSearch>) {
  const bar = mount(ViewerSearchBar, { target: document.body, props: { search, onFocusChange: () => {} } })
  await tick()
  const input = document.querySelector<HTMLInputElement>('input[type="search"]')
  if (!input) throw new Error('no search field')
  return { bar, input }
}

async function typeInto(input: HTMLInputElement, value: string) {
  input.value = value
  input.setSelectionRange(value.length, value.length)
  input.dispatchEvent(new InputEvent('input', { inputType: 'insertText', bubbles: true }))
  await tick()
}

describe('ViewerSearchBar — the hex field', () => {
  it('shows a hex query as the Hex view does, however it was typed', async () => {
    const search = byteSearch(true)
    const { bar, input } = await mountBar(search)
    await typeInto(input, '50 4b0304')
    expect(input.value).toBe('50 4B 03 04')
    expect(search.searchQuery).toBe('50 4B 03 04')
    // `Aa` folds text only, so a hex query has none: `0x` alone switches to text.
    expect(document.querySelector('button[aria-label="Case sensitive"]')).toBeNull()
    await unmount(bar)
  })

  it('leaves a text query as typed', async () => {
    const search = byteSearch(false)
    const { bar, input } = await mountBar(search)
    await typeInto(input, 'ab cd')
    expect(input.value).toBe('ab cd')
    expect(document.querySelector('button[aria-label="Case sensitive"]')).not.toBeNull()
    await unmount(bar)
  })
})
