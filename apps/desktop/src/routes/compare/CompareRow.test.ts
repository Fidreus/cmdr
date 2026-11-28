/**
 * What one compare ROW shows for each kind: the marker and the word a screen reader gets, the
 * filler, the inline word spans, the fold button, the line-ending tag, and the continuation mark.
 */
import { describe, it, expect, afterEach, beforeEach, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'

import CompareRow from './CompareRow.svelte'
import { _setLocaleForTests } from '#lib/intl/locale.js'
import type { CompareRow as CompareRowData } from '#lib/tauri-commands/index.js'
import { cell, equalRow, row } from './compare-test-fixtures'

beforeEach(() => {
  document.body.innerHTML = ''
  _setLocaleForTests('en-US')
})

afterEach(() => {
  _setLocaleForTests(null)
})

function mountRow(data: CompareRowData | undefined, onExpandFold: (foldId: number) => void = () => undefined) {
  const target = document.createElement('div')
  document.body.appendChild(target)
  const instance = mount(CompareRow, { target, props: { row: data, rowNumber: 4, gutterWidth: 5, onExpandFold } })
  return { target, instance }
}

const cellsOf = (target: HTMLElement) => [...target.querySelectorAll<HTMLElement>('.cell')]
const srWords = (el: Element) => [...el.querySelectorAll('.sr-only')].map((node) => node.textContent)

describe('CompareRow kinds', () => {
  it('draws an equal row plain: 1-based numbers, no marker, no hidden word', async () => {
    const { target, instance } = mountRow(equalRow('same', 6))
    await tick()

    const [left, right] = cellsOf(target)
    expect(left.querySelector('.number')?.textContent).toBe('7')
    expect(right.querySelector('.number')?.textContent).toBe('7')
    expect(left.querySelector('.marker')?.textContent).toBe('')
    expect(left.classList.contains('added') || left.classList.contains('removed')).toBe(false)
    expect(srWords(left)).toEqual([])
    await unmount(instance)
  })

  it('marks a removed row on the left with a minus and leaves a hatched filler on the right', async () => {
    const { target, instance } = mountRow(row('removed', cell('gone', 2), null))
    await tick()

    const [left, right] = cellsOf(target)
    expect(left.classList.contains('removed')).toBe(true)
    expect(left.querySelector('.marker')?.textContent).toBe('−')
    expect(left.querySelector('.gutter')?.getAttribute('aria-hidden')).toBe('true')
    expect(srWords(left)).toEqual(['Removed'])
    expect(right.classList.contains('filler')).toBe(true)
    expect(right.getAttribute('aria-hidden')).toBe('true')
    expect(right.querySelector('.number')).toBeNull()
    await unmount(instance)
  })

  it('marks an added row on the right with a plus and fills the left', async () => {
    const { target, instance } = mountRow(row('added', null, cell('new', 8)))
    await tick()

    const [left, right] = cellsOf(target)
    expect(left.classList.contains('filler')).toBe(true)
    expect(right.classList.contains('added')).toBe(true)
    expect(right.querySelector('.marker')?.textContent).toBe('+')
    expect(srWords(right)).toEqual(['Added'])
    await unmount(instance)
  })

  it('marks a changed pair with a tilde, the left reading removed and the right added', async () => {
    const { target, instance } = mountRow(row('changed', cell('old', 1), cell('new', 1)))
    await tick()

    const [left, right] = cellsOf(target)
    expect(left.querySelector('.marker')?.textContent).toBe('~')
    expect(right.querySelector('.marker')?.textContent).toBe('~')
    expect(left.classList.contains('removed')).toBe(true)
    expect(right.classList.contains('added')).toBe(true)
    expect(srWords(left)).toEqual(['Changed'])
    expect(srWords(right)).toEqual(['Changed'])
    await unmount(instance)
  })

  it('draws an unloaded row as an empty placeholder hidden from assistive tech', async () => {
    const { target, instance } = mountRow(undefined)
    await tick()

    const placeholder = target.querySelector('.row')
    expect(placeholder?.classList.contains('placeholder')).toBe(true)
    expect(placeholder?.getAttribute('aria-hidden')).toBe('true')
    expect(placeholder?.getAttribute('data-row')).toBe('4')
    await unmount(instance)
  })
})

describe('CompareRow inline changes', () => {
  it('wraps exactly the changed words (UTF-16 ranges) in inline spans', async () => {
    const left = cell('let total = 1', 0, { inline: [{ start: 12, len: 1 }] })
    const right = cell('let total = 22', 0, { inline: [{ start: 12, len: 2 }] })
    const { target, instance } = mountRow(row('changed', left, right))
    await tick()

    const [leftCell, rightCell] = cellsOf(target)
    expect([...leftCell.querySelectorAll('.inline')].map((span) => span.textContent)).toEqual(['1'])
    expect([...rightCell.querySelectorAll('.inline')].map((span) => span.textContent)).toEqual(['22'])
    expect(leftCell.querySelector('.text-inner')?.textContent).toBe('let total = 1')
    await unmount(instance)
  })
})

describe('CompareRow fold', () => {
  it('shows one button naming the hidden lines and expands that fold by id', async () => {
    const onExpandFold = vi.fn()
    const { target, instance } = mountRow(row('fold', null, null, { foldId: 7, hiddenLines: 1234 }), onExpandFold)
    await tick()

    const button = target.querySelector('button')
    expect(button?.textContent.trim()).toBe('1,234 unchanged lines')
    expect(target.querySelectorAll('.cell')).toHaveLength(0)
    button?.click()
    expect(onExpandFold).toHaveBeenCalledWith(7)
    await unmount(instance)
  })

  it('uses the singular for one line', async () => {
    const { target, instance } = mountRow(row('fold', null, null, { foldId: 1, hiddenLines: 1 }))
    await tick()

    expect(target.querySelector('button')?.textContent.trim()).toBe('1 unchanged line')
    await unmount(instance)
  })
})

describe('CompareRow line endings and continuation', () => {
  it('tags a pair that differs only by its line ending, naming each side', async () => {
    const { target, instance } = mountRow(
      row('changed', cell('same', 3, { eol: 'crLf' }), cell('same', 3, { eol: 'lf' })),
    )
    await tick()

    const [left, right] = cellsOf(target)
    expect(left.querySelector('.eol-tag')?.textContent).toBe('CRLF')
    expect(right.querySelector('.eol-tag')?.textContent).toBe('LF')
    expect(srWords(left)).toContain('Line ending:')
    await unmount(instance)
  })

  it('shows no tag when the text itself differs, or when the endings match', async () => {
    const differ = mountRow(row('changed', cell('a', 0, { eol: 'crLf' }), cell('b', 0, { eol: 'lf' })))
    await tick()
    expect(differ.target.querySelector('.eol-tag')).toBeNull()
    await unmount(differ.instance)

    const match = mountRow(equalRow('same', 0, 'crLf'))
    await tick()
    expect(match.target.querySelector('.eol-tag')).toBeNull()
    await unmount(match.instance)
  })

  it('marks a cell Cmdr split, keeping the glyph out of the DOM text', async () => {
    const { target, instance } = mountRow(
      row('equal', cell('long', 0, { continues: true }), cell('long', 0, { continues: true })),
    )
    await tick()

    const [left] = cellsOf(target)
    const mark = left.querySelector('.row-continues')
    expect(mark?.getAttribute('aria-hidden')).toBe('true')
    expect(mark?.textContent).toBe('')
    expect(left.querySelector('.text')?.textContent).not.toContain('⏎')
    expect(srWords(left)[0]).toMatch(/no actual line break/)
    await unmount(instance)
  })
})
