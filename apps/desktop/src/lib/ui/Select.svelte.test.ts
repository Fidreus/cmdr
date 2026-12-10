/**
 * `Select` is controlled: the trigger shows the parent's `value`, never a pick the parent didn't
 * adopt. That's what lets a dropdown carry an action row ("Open themes folder", "Choose an app…")
 * whose pick runs something and leaves the real selection showing.
 */

import { describe, it, expect, vi, afterEach } from 'vitest'
import { flushSync, mount, tick, unmount } from 'svelte'
import Select from './Select.svelte'

const ITEMS = [
  { value: 'a', label: 'Apple' },
  { value: 'b', label: 'Banana' },
  { value: 'act', label: 'Do a thing' },
]

let mounted: { target: HTMLElement; instance: ReturnType<typeof mount> } | undefined

function mountSelect(props: { value: string; onChange: (value: string) => void }): HTMLElement {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mounted = {
    target,
    instance: mount(Select, {
      target,
      props: {
        items: ITEMS,
        ariaLabel: 'Fruit',
        get value() {
          return props.value
        },
        onChange: (v: string) => {
          props.onChange(v)
        },
      },
    }),
  }
  flushSync()
  return target
}

function shown(target: HTMLElement): string {
  return target.querySelector('.select-trigger')?.textContent.trim() ?? ''
}

async function pick(target: HTMLElement, value: string): Promise<void> {
  target.querySelector<HTMLButtonElement>('.select-trigger')?.click()
  await tick()
  document.querySelector<HTMLElement>(`[data-part="item"][data-value="${value}"]`)?.click()
  await tick()
  await tick()
}

afterEach(() => {
  if (mounted) {
    void unmount(mounted.instance)
    mounted.target.remove()
    mounted = undefined
  }
  document.body.innerHTML = ''
})

describe('Select', () => {
  it('shows a pick the parent adopts', async () => {
    const props = $state({ value: 'a', onChange: (v: string) => (props.value = v) })
    const target = mountSelect(props)
    await pick(target, 'b')

    expect(shown(target)).toBe('Banana')
  })

  it('keeps showing the real selection after a pick the parent turns into an action', async () => {
    const onChange = vi.fn()
    const target = mountSelect({ value: 'a', onChange })
    await pick(target, 'act')

    expect(onChange).toHaveBeenCalledWith('act')
    expect(shown(target)).toBe('Apple')
  })

  it('follows the parent when it moves the value later, after a rejected pick', async () => {
    const props = $state({ value: 'a', onChange: () => {} })
    const target = mountSelect(props)
    await pick(target, 'act')
    props.value = 'b'
    await tick()

    expect(shown(target)).toBe('Banana')
  })
})
