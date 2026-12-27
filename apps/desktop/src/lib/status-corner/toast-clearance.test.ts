import { afterEach, describe, expect, it, vi } from 'vitest'
import { publishCornerBottom, STATUS_CORNER_BOTTOM_VAR, STATUS_CORNER_INSET_VAR } from './toast-clearance'

const published = () => document.documentElement.style.getPropertyValue(STATUS_CORNER_BOTTOM_VAR)

describe('publishCornerBottom', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  // Regression: at 125% zoom the "Still running in the background" toast covered the copy's progress chip.
  it('publishes the corner’s bottom edge, follows it as the corner resizes, and clears it on stop', () => {
    let resized: (() => void) | undefined
    vi.stubGlobal(
      'ResizeObserver',
      class {
        constructor(callback: () => void) {
          resized = callback
        }
        observe() {}
        disconnect() {}
      },
    )
    const corner = document.createElement('div')
    let bottom = 20
    corner.getBoundingClientRect = () => ({ bottom }) as DOMRect

    const stop = publishCornerBottom(corner)
    expect(published()).toBe('20px')
    bottom = 33.5
    resized?.()
    expect(published()).toBe('33.5px')
    stop()
    expect(published()).toBe('')
  })

  // Regression: the corner item for edited files ran over the window's title in a narrow window.
  it('says how much of the title bar the corner takes', () => {
    const inset = () => document.documentElement.style.getPropertyValue(STATUS_CORNER_INSET_VAR)
    vi.spyOn(document.documentElement, 'clientWidth', 'get').mockReturnValue(640)
    const corner = document.createElement('div')
    corner.getBoundingClientRect = () => ({ bottom: 20, left: 325 }) as DOMRect
    const stop = publishCornerBottom(corner)
    expect(inset()).toBe('315px')
    stop()
    expect(inset()).toBe('')
    vi.restoreAllMocks()
  })

  // The corner moves between the window's corner and the tab row as the main-menu button comes
  // and goes, and the outgoing corner's stop may run after the incoming one has published.
  it('leaves the variable alone when a corner that has since been replaced stops', () => {
    const cornerAt = (bottom: number) => {
      const corner = document.createElement('div')
      corner.getBoundingClientRect = () => ({ bottom }) as DOMRect
      return corner
    }
    const stopOld = publishCornerBottom(cornerAt(20))
    const stopNew = publishCornerBottom(cornerAt(40))
    stopOld()
    expect(published()).toBe('40px')
    stopNew()
    expect(published()).toBe('')
  })
})
