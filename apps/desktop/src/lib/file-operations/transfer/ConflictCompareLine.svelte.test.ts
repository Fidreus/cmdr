/**
 * What the prompt's own tests can't hold still: the moment its binding still has
 * the LAST operation's session, which has a clash 1 of its own, and a host that
 * hands over the same clash again.
 */

import { it, expect, vi, afterEach } from 'vitest'
import { flushSync, mount, unmount } from 'svelte'
import type { WriteConflictEvent } from '#lib/ipc/bindings.js'

const stale = vi.hoisted(() => ({
  operationId: 'op-a',
  conflictCompare: { conflictId: 1, bytesCompared: 1, totalBytes: 1, verdict: { type: 'same' } },
}))
vi.mock('../operation-session/bind-operation-session.svelte', () => ({
  bindOperationSession: () => ({ current: stale }),
}))

import ConflictCompareLine from './ConflictCompareLine.svelte'

let mounted: ReturnType<typeof mount> | null = null
afterEach(() => {
  if (mounted) void unmount(mounted)
  mounted = null
  document.body.innerHTML = ''
})

function shownFor(operationId: string): string | undefined {
  const conflictEvent = { operationId, conflictId: 1, comparing: true } as WriteConflictEvent
  mounted = mount(ConflictCompareLine, { target: document.body, props: { conflictEvent, reclaimFocus: () => {} } })
  flushSync()
  return document.querySelector<HTMLElement>('[data-compare]')?.dataset.compare
}

it('shows the verdict of its own operation’s clash', () => {
  expect(shownFor('op-a')).toBe('same')
})

it('says a verdict once, however often the host hands over the same clash', () => {
  const conflictEvent = { operationId: 'op-a', conflictId: 1, comparing: true } as WriteConflictEvent
  const reclaimFocus = vi.fn()
  const props = $state({ conflictEvent, reclaimFocus })
  mounted = mount(ConflictCompareLine, { target: document.body, props })
  flushSync()
  expect(reclaimFocus).toHaveBeenCalledTimes(1)

  props.conflictEvent = { ...conflictEvent }
  flushSync()
  expect(reclaimFocus).toHaveBeenCalledTimes(1)
})

it('ignores another operation’s clash of the same number', () => {
  expect(shownFor('op-b')).toBe('comparing')
})
