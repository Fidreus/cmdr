/**
 * Tier 3 a11y tests for `ReorderDragOverlay.svelte`, the ghost and landing line a tab drag
 * and a Full view column drag both draw.
 */

import { describe, it, expect } from 'vitest'
import { mount, tick } from 'svelte'
import ReorderDragOverlay from './ReorderDragOverlay.svelte'
import type { ReorderDragView } from './reorder-drag-view'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

describe('ReorderDragOverlay', () => {
  const view = (overrides: Partial<ReorderDragView> = {}): ReorderDragView => ({
    label: 'Documents',
    ghost: { left: 40, top: 0, width: 120, height: 28 },
    overTarget: true,
    line: { left: 207.5, top: 0, height: 28 },
    refused: false,
    ...overrides,
  })

  function mountOverlay(props: { view: ReorderDragView | null }): HTMLElement {
    document.body.innerHTML = ''
    const target = document.createElement('div')
    document.body.appendChild(target)
    mount(ReorderDragOverlay, { target, props })
    return target
  }

  it('draws nothing while nothing is being dragged', () => {
    expect(mountOverlay({ view: null }).children).toHaveLength(0)
  })

  it('draws the ghost and the landing line where the controller put them', () => {
    const target = mountOverlay({ view: view() })
    const ghost = target.querySelector<HTMLElement>('.ghost')
    const line = target.querySelector<HTMLElement>('.drop-line')

    expect(ghost?.textContent.trim()).toBe('Documents')
    expect(ghost?.style.left).toBe('40px')
    expect(ghost?.style.width).toBe('120px')
    expect(line?.style.left).toBe('207.5px')
    expect(ghost?.classList.contains('cannot-drop')).toBe(false)
  })

  it('draws no line, and the refusal cursor, over a row that refuses the item', () => {
    const target = mountOverlay({ view: view({ line: null, refused: true }) })

    expect(target.querySelector('.drop-line')).toBeNull()
    expect(target.querySelector('.reorder-drag-layer')?.classList.contains('refused')).toBe(true)
    expect(target.querySelector('.ghost')?.classList.contains('cannot-drop')).toBe(true)
  })

  it('fades the ghost off the row, where a release cancels', () => {
    const target = mountOverlay({ view: view({ overTarget: false, line: null }) })

    expect(target.querySelector('.ghost')?.classList.contains('cannot-drop')).toBe(true)
    expect(target.querySelector('.reorder-drag-layer')?.classList.contains('refused')).toBe(false)
  })

  it('has no a11y violations mid-drag', async () => {
    const target = mountOverlay({ view: view() })
    await tick()
    await expectNoA11yViolations(target)
  })
})
