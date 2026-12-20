import { afterEach, describe, expect, it, vi } from 'vitest'
import type { ListingProgressEvent } from '#lib/ipc/bindings.js'
import { LISTING_LOADING_DELAY_MS } from '../listing/listing-presentation.svelte'
import { createSortHold } from './sort-hold.svelte'

afterEach(() => {
  vi.useRealTimers()
})

function fixture() {
  let listener: ((event: ListingProgressEvent) => void) | null = null
  const unlisten = vi.fn()
  const subscribe = vi.fn((fn: (event: ListingProgressEvent) => void) => {
    listener = fn
    return Promise.resolve(unlisten)
  })
  const hold = createSortHold({ subscribe })
  const emit = (listingId: string, done: number, total: number) => {
    listener?.({ listingId, loadedCount: 0, phase: { kind: 'readingTags', done, total } })
  }
  return { hold, emit, unlisten, subscribe }
}

describe('createSortHold', () => {
  it('is active at once but shows its cover only after the grace period, so a fast settle never flashes it', () => {
    vi.useFakeTimers()
    const { hold } = fixture()

    hold.begin('listing-1', () => {})
    expect(hold.active).toBe(true)
    expect(hold.visible).toBe(false)

    vi.advanceTimersByTime(LISTING_LOADING_DELAY_MS - 1)
    expect(hold.visible).toBe(false)
    vi.advanceTimersByTime(1)
    expect(hold.visible).toBe(true)
  })

  it('never shows when it ends inside the grace period', () => {
    vi.useFakeTimers()
    const { hold } = fixture()

    hold.end(hold.begin('listing-1', () => {}))
    vi.advanceTimersByTime(LISTING_LOADING_DELAY_MS * 2)

    expect(hold.active).toBe(false)
    expect(hold.visible).toBe(false)
  })

  it('follows the reading-tags progress of its own listing only', () => {
    const { hold, emit } = fixture()
    hold.begin('listing-1', () => {})
    expect(hold.phase).toEqual({ kind: 'readingTags', done: 0, total: 0 })

    emit('listing-2', 5, 10)
    expect(hold.phase).toEqual({ kind: 'readingTags', done: 0, total: 0 })
    emit('listing-1', 40, 200)
    expect(hold.phase).toEqual({ kind: 'readingTags', done: 40, total: 200 })
  })

  it('lets only its own request release it: a late end of a replaced hold keeps the newer one', () => {
    const { hold } = fixture()
    const first = hold.begin('listing-1', () => {})
    const second = hold.begin('listing-1', () => {})

    hold.end(first)
    expect(hold.active).toBe(true)
    hold.end(second)
    expect(hold.active).toBe(false)
  })

  it('runs the registered cancel on Escape, and says whether there was a hold', async () => {
    const { hold, unlisten } = fixture()
    expect(hold.cancel()).toBe(false)

    const onCancel = vi.fn()
    hold.begin('listing-1', onCancel)
    await Promise.resolve()
    expect(hold.cancel()).toBe(true)
    expect(onCancel).toHaveBeenCalledOnce()

    hold.release()
    expect(unlisten).toHaveBeenCalledOnce()
  })

  it('drops a subscription that lands after its hold ended', async () => {
    const { hold, unlisten } = fixture()
    hold.end(hold.begin('listing-1', () => {}))
    await Promise.resolve()
    await Promise.resolve()
    expect(unlisten).toHaveBeenCalledOnce()
  })
})
