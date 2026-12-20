/**
 * A tab's column order in a mounted Full list: the header cells, the grid tracks, and every
 * row's cells follow it, Name always first, and the rename field spans Name plus only the
 * Git and Ext tracks right after it. The order math itself is pinned in
 * `full-list-column-model.test.ts`, the drag in `full-list-column-reorder.svelte.test.ts`.
 */

import { describe, it, expect, vi } from 'vitest'
import { fileEntry, mountFullList } from './test-full-list'
import type { ColumnOrder, OptionalColumn } from './full-list-column-model'
import type { RenameState } from '../rename/rename-state.svelte'

vi.mock('#lib/tauri-commands/index.js', async () => (await import('./test-file-list-mocks')).tauriCommandsMock())
vi.mock('#lib/icon-cache.js', async () => (await import('./test-file-list-mocks')).iconCacheMock())
vi.mock('#lib/indexing/index-state.svelte.js', async () => (await import('./test-file-list-mocks')).indexStateMock())
vi.mock('#lib/settings/reactive-settings.svelte.js', async () =>
  (await import('./test-file-list-mocks')).reactiveSettingsMock(),
)
vi.mock('#lib/settings/settings-store.js', async () => (await import('./test-file-list-mocks')).settingsStoreMock())

const entries = [fileEntry({ name: 'notes.txt' }), fileEntry({ name: 'photo.jpg' })]
const DATE_FIRST: ColumnOrder = ['date', 'size', 'git', 'ext', 'tags', 'attributes']

function renaming(path: string): RenameState {
  return {
    active: true,
    target: {
      path,
      originalName: 'notes.txt',
      parentPath: '/root',
      isDirectory: false,
      nameKind: 'file',
      initiator: 'user',
    },
    currentName: 'notes.txt',
    validation: { severity: 'ok', message: '' },
    shaking: false,
    focusTrigger: 0,
    sessionId: 1,
  }
}

/** The header's cell words, left to right. */
function headerWords(target: HTMLElement): string[] {
  const cells = [...target.querySelectorAll('.header-row > :not(.column-resize-handle):not(.header-icon)')]
  return cells.map((el) => (el.querySelector('.label') ?? el).textContent.trim())
}

/** Each optional cell's CSS `order` on the first row, by column. */
function cellOrder(row: HTMLElement): Partial<Record<OptionalColumn, string>> {
  const order: Partial<Record<OptionalColumn, string>> = {}
  for (const column of ['git', 'ext', 'tags', 'size', 'date', 'attributes'] as const) {
    const value = row.querySelector<HTMLElement>(`.col-${column}`)?.style.order ?? ''
    if (value !== '') order[column] = value
  }
  return order
}

describe('column order', () => {
  it('draws the default order when the tab has none', async () => {
    const list = await mountFullList({ entries })
    expect(headerWords(list.target)).toEqual(['Name', 'Ext', 'Size', 'Modified'])
    expect(cellOrder(list.rows()[0])).toEqual({ ext: '1', size: '2', date: '3' })
  })

  it('lays the header, the tracks, and the rows out in the tab’s order, Name first', async () => {
    const list = await mountFullList({ entries, props: { columnOrder: DATE_FIRST } })
    expect(headerWords(list.target)).toEqual(['Name', 'Modified', 'Size', 'Ext'])
    expect(cellOrder(list.rows()[0])).toEqual({ date: '1', size: '2', ext: '3' })
    const template = list.target.querySelector<HTMLElement>('.header-row')?.style.gridTemplateColumns ?? ''
    expect(list.rows()[0].style.gridTemplateColumns).toBe(template)
  })

  it('moves a column through the header’s keys, handing the tab its new order', async () => {
    const changes: ColumnOrder[] = []
    const list = await mountFullList({
      entries,
      props: { columnOrder: DATE_FIRST, onColumnOrderChange: (next: ColumnOrder) => changes.push(next) },
    })
    const ext = list.target.querySelector('button[data-column="ext"]')
    ext?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'PageUp', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }),
    )
    expect(changes).toEqual([['date', 'ext', 'size', 'git', 'tags', 'attributes']])
  })

  it('offers no moving where the order isn’t the tab’s (search results)', async () => {
    const list = await mountFullList({ entries, props: { columnOrder: DATE_FIRST } })
    const event = new KeyboardEvent('keydown', {
      key: 'PageUp',
      ctrlKey: true,
      shiftKey: true,
      bubbles: true,
      cancelable: true,
    })
    list.target.querySelector('button[data-column="ext"]')?.dispatchEvent(event)
    expect(event.defaultPrevented).toBe(false)
  })

  it('spans the rename field over Name and an Ext right after it, its cell giving way', async () => {
    const list = await mountFullList({ entries, props: { renameState: renaming('/root/notes.txt') } })
    const row = list.rows()[0]
    expect(row.querySelector<HTMLElement>('.col-rename')?.style.gridColumn).toBe('2 / span 2')
    expect(row.querySelector('.col-ext')).toBeNull()
  })

  it('keeps a moved-away Ext drawing its cell during a rename, the field on Name alone', async () => {
    const list = await mountFullList({
      entries,
      props: { columnOrder: DATE_FIRST, renameState: renaming('/root/notes.txt') },
    })
    const row = list.rows()[0]
    expect(row.querySelector<HTMLElement>('.col-rename')?.style.gridColumn).toBe('2 / span 1')
    expect(row.querySelector('.col-ext')).not.toBeNull()
  })
})
