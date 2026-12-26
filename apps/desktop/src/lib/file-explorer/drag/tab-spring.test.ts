import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createTabSpring, TAB_SPRING_DELAY_MS, type HoveredTab } from './tab-spring'

const tab = (tabId: string, paneId: 'left' | 'right' = 'left'): HoveredTab => ({ paneId, tabId })

describe('createTabSpring', () => {
  const open = vi.fn<(tab: HoveredTab) => void>()

  beforeEach(() => {
    vi.useFakeTimers()
    open.mockClear()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('opens a tab the drag stays on, and no sooner', () => {
    const spring = createTabSpring(open)
    spring.hover(tab('a'))
    vi.advanceTimersByTime(TAB_SPRING_DELAY_MS - 1)
    expect(open).not.toHaveBeenCalled()
    vi.advanceTimersByTime(1)
    expect(open.mock.calls).toEqual([[tab('a')]])
  })

  it('counts from reaching the tab, however many events a still cursor sends', () => {
    const spring = createTabSpring(open)
    for (let elapsed = 0; elapsed < TAB_SPRING_DELAY_MS; elapsed += 50) {
      spring.hover(tab('a'))
      vi.advanceTimersByTime(50)
    }
    expect(open).toHaveBeenCalledTimes(1)
  })

  it('opens a tab once per stay, not again while the drag keeps still there', () => {
    const spring = createTabSpring(open)
    spring.hover(tab('a'))
    vi.advanceTimersByTime(TAB_SPRING_DELAY_MS)
    spring.hover(tab('a'))
    vi.advanceTimersByTime(TAB_SPRING_DELAY_MS * 3)
    expect(open).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['another tab', tab('b')],
    ['a tab with the same id in the other pane', tab('a', 'right')],
  ])('starts over on %s', (_, next) => {
    const spring = createTabSpring(open)
    spring.hover(tab('a'))
    vi.advanceTimersByTime(TAB_SPRING_DELAY_MS - 1)
    spring.hover(next)
    vi.advanceTimersByTime(TAB_SPRING_DELAY_MS - 1)
    expect(open).not.toHaveBeenCalled()
    vi.advanceTimersByTime(1)
    expect(open.mock.calls).toEqual([[next]])
  })

  it.each([
    [
      'the drag moves off the tabs',
      (spring: ReturnType<typeof createTabSpring>) => {
        spring.hover(null)
      },
    ],
    [
      'the drag ends',
      (spring: ReturnType<typeof createTabSpring>) => {
        spring.cancel()
      },
    ],
  ])('opens nothing once %s', (_, end) => {
    const spring = createTabSpring(open)
    spring.hover(tab('a'))
    end(spring)
    vi.advanceTimersByTime(TAB_SPRING_DELAY_MS * 2)
    expect(open).not.toHaveBeenCalled()
  })

  it('counts afresh when the drag comes back to a tab it left', () => {
    const spring = createTabSpring(open)
    spring.hover(tab('a'))
    vi.advanceTimersByTime(TAB_SPRING_DELAY_MS - 1)
    spring.hover(null)
    spring.hover(tab('a'))
    vi.advanceTimersByTime(TAB_SPRING_DELAY_MS - 1)
    expect(open).not.toHaveBeenCalled()
    vi.advanceTimersByTime(1)
    expect(open).toHaveBeenCalledTimes(1)
  })
})
