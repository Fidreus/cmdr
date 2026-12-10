import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { observeResizeDeferred } from './resize-observer-deferred'

/** A `ResizeObserver` the test fires by hand, one instance per `new`. */
class ManualResizeObserver {
  static last: ManualResizeObserver | null = null
  readonly observed: Element[] = []
  disconnected = false
  private readonly callback: ResizeObserverCallback
  constructor(callback: ResizeObserverCallback) {
    this.callback = callback
    ManualResizeObserver.last = this
  }
  observe(el: Element): void {
    this.observed.push(el)
  }
  unobserve(): void {}
  disconnect(): void {
    this.disconnected = true
  }
  fire(): void {
    this.callback([], this)
  }
}

function lastObserver(): ManualResizeObserver {
  if (!ManualResizeObserver.last) throw new Error('nothing observed')
  return ManualResizeObserver.last
}

beforeEach(() => {
  vi.useFakeTimers()
  ManualResizeObserver.last = null
  vi.stubGlobal('ResizeObserver', ManualResizeObserver)
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('observeResizeDeferred', () => {
  it('observes every target', () => {
    const a = document.createElement('div')
    const b = document.createElement('div')
    observeResizeDeferred([a, b], () => undefined)
    expect(lastObserver().observed).toEqual([a, b])
    observeResizeDeferred(a, () => undefined)
    expect(lastObserver().observed).toEqual([a])
  })

  it('runs nothing inside the callback, then once in a task after it', () => {
    const onResize = vi.fn()
    observeResizeDeferred(document.createElement('div'), onResize)
    lastObserver().fire()
    expect(onResize).not.toHaveBeenCalled()
    vi.runAllTimers()
    expect(onResize).toHaveBeenCalledTimes(1)
  })

  it('coalesces a round of notifications into one call', () => {
    const onResize = vi.fn()
    observeResizeDeferred([document.createElement('div'), document.createElement('div')], onResize)
    lastObserver().fire()
    lastObserver().fire()
    lastObserver().fire()
    vi.runAllTimers()
    expect(onResize).toHaveBeenCalledTimes(1)
    lastObserver().fire()
    vi.runAllTimers()
    expect(onResize).toHaveBeenCalledTimes(2)
  })

  it('drops a pending call on disconnect', () => {
    const onResize = vi.fn()
    const disconnect = observeResizeDeferred(document.createElement('div'), onResize)
    lastObserver().fire()
    disconnect()
    vi.runAllTimers()
    expect(onResize).not.toHaveBeenCalled()
    expect(lastObserver().disconnected).toBe(true)
  })

  it('is a no-op without a ResizeObserver', () => {
    vi.stubGlobal('ResizeObserver', undefined)
    const disconnect = observeResizeDeferred(document.createElement('div'), () => undefined)
    expect(() => {
      disconnect()
    }).not.toThrow()
  })
})
