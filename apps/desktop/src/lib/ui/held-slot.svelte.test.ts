/**
 * `heldSlot`: the live slot while it's set, the last value for one tick after it clears, then nothing. The dialog
 * hosts' end-to-end cases: `AboutThisDialog.slot-close.svelte.test.ts` and `dialog-state.transfer-confirm.svelte.test.ts`.
 */

import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushSync } from 'svelte'
import { heldSlot } from './held-slot.svelte'

let stop: (() => void) | null = null

afterEach(() => {
  stop?.()
  stop = null
  vi.useRealTimers()
})

function setUp(initial: { id: number } | null) {
  let slot = $state.raw<{ id: number } | null>(initial)
  let held: { readonly current: { id: number } | null } | null = null
  stop = $effect.root(() => {
    held = heldSlot(() => slot)
  })
  flushSync()
  return {
    set: (value: { id: number } | null) => {
      slot = value
      flushSync()
    },
    current: () => held?.current ?? null,
  }
}

describe('heldSlot', () => {
  it('reads the live slot while it is set, and follows a swap', () => {
    const first = { id: 1 }
    const second = { id: 2 }
    const host = setUp(first)
    expect(host.current()).toBe(first)
    host.set(second)
    expect(host.current()).toBe(second)
  })

  it('holds the last value once the slot clears, and lets go a tick later', () => {
    vi.useFakeTimers()
    const first = { id: 1 }
    const host = setUp(first)
    host.set(null)
    expect(host.current()).toBe(first)
    vi.runAllTimers()
    expect(host.current()).toBeNull()
  })

  it('keeps a slot that came back before the tick', () => {
    vi.useFakeTimers()
    const host = setUp({ id: 1 })
    host.set(null)
    const next = { id: 3 }
    host.set(next)
    vi.runAllTimers()
    expect(host.current()).toBe(next)
  })

  it('starts empty on an empty slot', () => {
    expect(setUp(null).current()).toBeNull()
  })
})
