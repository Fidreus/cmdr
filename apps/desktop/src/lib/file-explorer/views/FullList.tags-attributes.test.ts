/**
 * The Tags and Attributes cells in Full view: what each draws, that Name's dots hand over to the
 * Tags column exactly while it shows, and that a row's spoken name carries both cells.
 */

import { describe, it, expect, vi } from 'vitest'
import { tick } from 'svelte'
import { fileEntry, mountFullList } from './test-full-list'
import type { VisibleColumns } from './full-list-column-model'
import type { ToggleableColumn } from './full-list-column-model'
import { attributesCellText } from './attributes-cell'
import { DOS_ATTRIBUTE, USER_FLAG } from './listed-flags'

vi.mock('#lib/tauri-commands/index.js', async () => (await import('./test-file-list-mocks')).tauriCommandsMock())
vi.mock('#lib/icon-cache.js', async () => (await import('./test-file-list-mocks')).iconCacheMock())
vi.mock('#lib/indexing/index-state.svelte.js', async () => (await import('./test-file-list-mocks')).indexStateMock())
vi.mock('#lib/settings/reactive-settings.svelte.js', async () =>
  (await import('./test-file-list-mocks')).reactiveSettingsMock({ getShowTags: () => true }),
)
vi.mock('#lib/settings/settings-store.js', async () => (await import('./test-file-list-mocks')).settingsStoreMock())

const entries = [
  fileEntry({
    name: 'tagged.txt',
    tags: [
      { name: 'Work', color: 0 },
      { name: 'Red', color: 6 },
      { name: 'Urgent', color: 6 },
    ],
    permissions: 0o644,
    listedFlags: { user: USER_FLAG.locked | USER_FLAG.hidden },
  }),
  fileEntry({
    name: 'share.txt',
    permissions: 0,
    listedFlags: { dos: DOS_ATTRIBUTE.readOnly | DOS_ATTRIBUTE.archive },
  }),
  fileEntry({ name: 'plain.txt', permissions: 0o755 }),
]

async function mountWith(visible: ToggleableColumn[]) {
  const visibleColumns: VisibleColumns = new Set(visible)
  const list = await mountFullList({ entries, props: { visibleColumns } })
  const row = (name: string): HTMLElement => {
    const found = list.rows().find((r) => r.dataset.filename === name)
    if (!found) throw new Error(`no row ${name}`)
    return found
  }
  return { list, row }
}

describe('Tags column', () => {
  it('draws a system color tag as a dot with no word, and a named tag as a pill with its name', async () => {
    const { row } = await mountWith(['tags', 'size', 'date'])
    const cell = row('tagged.txt').querySelector('.col-tags')
    expect(cell?.querySelectorAll('.tag-dot')).toHaveLength(1)
    const pills = [...(cell?.querySelectorAll('.tag-pill') ?? [])]
    expect(pills.map((p) => p.textContent.trim())).toEqual(['Work', 'Urgent'])
    expect(pills.map((p) => p.classList.contains('neutral'))).toEqual([true, false])
    // "Red" is only a dot: its word is nowhere in the cell.
    expect(cell?.textContent).not.toContain('Red')
    expect(row('plain.txt').querySelector('.col-tags')?.children).toHaveLength(0)
  })

  it('takes the dots out of Name while it shows, and leaves them there while it’s hidden', async () => {
    const shown = await mountWith(['tags', 'size', 'date'])
    expect(shown.row('tagged.txt').querySelector('.col-name .tag-dots')).toBeNull()
    expect(shown.row('tagged.txt').querySelector('.col-tags')).not.toBeNull()

    const hidden = await mountWith(['size', 'date'])
    expect(hidden.row('tagged.txt').querySelector('.col-name .tag-dots')).not.toBeNull()
    expect(hidden.row('tagged.txt').querySelector('.col-tags')).toBeNull()
  })

  it('names the tags in the row’s spoken name in the cell’s order, dots first, with the column on or off', async () => {
    const on = await mountWith(['tags', 'size', 'date'])
    expect(on.row('tagged.txt').getAttribute('aria-label')).toContain('(tagged) Red Work Urgent')
    // Off, the Name cell's dots carry the tags, and the name still says them.
    const off = await mountWith(['size', 'date'])
    expect(off.row('tagged.txt').getAttribute('aria-label')).toContain('(tagged) Red Work Urgent')
    expect(off.row('plain.txt').getAttribute('aria-label')).not.toContain('(tagged)')
  })
})

describe('Attributes column', () => {
  it('draws exactly what attributesCellText says, the measurer’s own text', async () => {
    const { row } = await mountWith(['attributes', 'size', 'date'])
    for (const entry of entries) {
      const expected = attributesCellText(entry.permissions, entry.listedFlags).text
      expect(row(entry.name).querySelector('.col-attributes')?.textContent).toBe(expected)
    }
    expect(row('tagged.txt').querySelector('.col-attributes')?.textContent).toBe('rw-r--r-- LH')
    expect(row('share.txt').querySelector('.col-attributes')?.textContent).toBe('RA')
  })

  it('names the cell and its flags in the row’s spoken name while the column is on', async () => {
    const { row } = await mountWith(['attributes', 'size', 'date'])
    expect(row('tagged.txt').getAttribute('aria-label')).toContain('(attributes) rw-r--r-- LH (Locked, Hidden)')
    expect(row('plain.txt').getAttribute('aria-label')).toContain('(attributes) rwxr-xr-x')
  })

  it('leaves the attributes track out of the row while the column is off', async () => {
    const { row } = await mountWith(['size', 'date'])
    expect(row('tagged.txt').querySelector('.col-attributes')).toBeNull()
    expect(row('tagged.txt').getAttribute('aria-label')).not.toContain('attributes')
  })
})

describe('the header', () => {
  it('sorts by the two new columns from their headers', async () => {
    const { list } = await mountWith(['tags', 'size', 'date', 'attributes'])
    await tick()
    const labels = [...list.target.querySelectorAll('.header-row .sortable-header .label')].map((el) => el.textContent)
    expect(labels).toEqual(['Name', 'Ext', 'Tags', 'Size', 'Modified', 'Attributes'])
  })
})
