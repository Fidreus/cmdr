/**
 * Behavior tests for `KeyValueList`: it's controlled, so every edit, add, and remove comes back as
 * the whole new list through `onchange`; a row's `error` reaches the user beside its fields; and
 * `secretValues` masks values until a row's own reveal toggle shows it.
 */

import { describe, expect, it } from 'vitest'
import { flushSync, mount, tick } from 'svelte'
import KeyValueList from './KeyValueList.svelte'
import type { KeyValueRow } from './key-value-list-types'

function mountList(initial: KeyValueRow[], secretValues = false) {
  const target = document.createElement('div')
  document.body.appendChild(target)
  const seen: KeyValueRow[][] = []
  let next = 0
  const props = $state({
    rows: initial,
    onchange: (rows: KeyValueRow[]) => {
      seen.push(rows)
      props.rows = rows
    },
    newRowId: () => `new-${String(++next)}`,
    nameLabel: 'Header name',
    valueLabel: 'Header value',
    addLabel: 'Add header',
    removeLabel: (name: string) => (name ? `Remove ${name}` : 'Remove this header'),
    showValueLabel: 'Show value',
    hideValueLabel: 'Hide value',
    secretValues,
    idPrefix: 'test',
  })
  mount(KeyValueList, { target, props })
  return { target, seen }
}

function typeInto(input: HTMLInputElement, text: string) {
  input.value = text
  input.dispatchEvent(new Event('input', { bubbles: true }))
}

const inputs = (target: HTMLElement) => Array.from(target.querySelectorAll<HTMLInputElement>('input'))
const buttonNamed = (target: HTMLElement, name: string) =>
  Array.from(target.querySelectorAll('button')).find(
    (b) => b.getAttribute('aria-label') === name || b.textContent.trim() === name,
  )

describe('KeyValueList', () => {
  it('reports a name or value edit as the whole new list', () => {
    const { target, seen } = mountList([{ id: 'a', name: 'X-Key', value: 'one' }])
    typeInto(inputs(target)[1], 'two')
    expect(seen.at(-1)).toEqual([{ id: 'a', name: 'X-Key', value: 'two' }])
    typeInto(inputs(target)[0], 'X-Other')
    expect(seen.at(-1)).toEqual([{ id: 'a', name: 'X-Other', value: 'two' }])
  })

  it('adds an empty row with a fresh id and focuses its name', async () => {
    const { target, seen } = mountList([])
    buttonNamed(target, 'Add header')?.click()
    flushSync()
    await tick()
    expect(seen.at(-1)).toEqual([{ id: 'new-1', name: '', value: '' }])
    expect(document.activeElement).toBe(inputs(target)[0])
  })

  it('removes the row whose button was pressed, named after the row', () => {
    const { target, seen } = mountList([
      { id: 'a', name: 'X-One', value: '1' },
      { id: 'b', name: '', value: '2' },
    ])
    expect(buttonNamed(target, 'Remove this header')).toBeDefined()
    buttonNamed(target, 'Remove X-One')?.click()
    expect(seen.at(-1)).toEqual([{ id: 'b', name: '', value: '2' }])
  })

  it('shows a row’s error and ties it to both fields', () => {
    const { target } = mountList([{ id: 'a', name: 'Host', value: 'x', error: 'Cmdr sets this one.' }])
    const message = target.querySelector('.row-error')
    expect(message?.textContent).toBe('Cmdr sets this one.')
    for (const input of inputs(target)) {
      expect(input.getAttribute('aria-describedby')).toBe(message?.id)
      expect(input.getAttribute('aria-invalid')).toBe('true')
    }
  })

  it('masks secret values until the row’s reveal toggle shows them', () => {
    const { target } = mountList([{ id: 'a', name: 'X-Key', value: 'secret' }], true)
    expect(inputs(target)[1].type).toBe('password')
    buttonNamed(target, 'Show value')?.click()
    flushSync()
    expect(inputs(target)[1].type).toBe('text')
    expect(buttonNamed(target, 'Hide value')).toBeDefined()
  })

  it('shows a row’s own placeholder in place of the list’s', () => {
    const { target } = mountList([{ id: 'a', name: 'X-Key', value: '', valuePlaceholder: 'Saved' }])
    expect(inputs(target)[1].placeholder).toBe('Saved')
  })
})
