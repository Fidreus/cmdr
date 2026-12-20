/**
 * The column-header drag against a real DOM: which presses grab a column, where the slots
 * and the landing line fall (from the layout, not from measured buttons), and what each way
 * of ending a drag does. The gesture's own lifecycle is pinned in depth through the tab
 * controller (`../tabs/tab-drag-controller.svelte.test.ts`); this pins the column's use of it.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createColumnReorder, type ColumnReorder } from './full-list-column-reorder.svelte'
import type { OptionalColumn } from './full-list-column-model'
import type { ColumnLayout } from './full-list-column-widths'

const HEADER_HEIGHT = 26

/**
 * Icon 16, Name 200, Ext 40, Size 70, Modified 95, 8 px gaps, 12 px of chrome on the left:
 * the tracks span Name 36–236, Ext 244–284, Size 292–362, and the date 370–465.
 */
const layout: ColumnLayout = {
  gridTemplate: '16px 1fr 40px 70px 95px',
  tracks: [
    { column: 'name', width: 200 },
    { column: 'ext', width: 40 },
    { column: 'size', width: 70 },
    { column: 'date', width: 95 },
  ],
}

interface Harness {
  reorder: ColumnReorder
  moves: { column: OptionalColumn; toIndex: number }[]
  /** Presses the header at `x`, on a sort button unless `onGap`. */
  press: (x: number, init?: PointerEventInit & { onGap?: boolean }) => void
}

function harness(options: { enabled?: boolean; shown?: OptionalColumn[] } = {}): Harness {
  const header = document.createElement('div')
  header.getBoundingClientRect = () => new DOMRect(0, 0, 500, HEADER_HEIGHT)
  const button = document.createElement('button')
  button.className = 'sortable-header'
  header.append(button)
  document.body.append(header)

  const moves: Harness['moves'] = []
  const reorder = createColumnReorder({
    header: () => header,
    layout: () => layout,
    iconWidth: () => 16,
    shown: () => options.shown ?? ['ext', 'size', 'date'],
    label: (column) => `label:${column}`,
    enabled: () => options.enabled ?? true,
    onMove: (column, toIndex) => moves.push({ column, toIndex }),
  })
  header.addEventListener('pointerdown', (e) => {
    reorder.press(e)
  })

  return {
    reorder,
    moves,
    press: (x, init = {}) => {
      const target = init.onGap ? header : button
      target.dispatchEvent(
        new PointerEvent('pointerdown', {
          bubbles: true,
          button: 0,
          isPrimary: true,
          pointerId: 1,
          clientX: x,
          clientY: 10,
          ...init,
        }),
      )
    },
  }
}

function pointer(type: 'pointermove' | 'pointerup', clientX: number, clientY = 10): void {
  const buttons = type === 'pointermove' ? 1 : 0
  window.dispatchEvent(
    new PointerEvent(type, { bubbles: true, isPrimary: true, pointerId: 1, buttons, clientX, clientY }),
  )
}

describe('column header drag', () => {
  let h: Harness

  beforeEach(() => {
    vi.useFakeTimers()
    document.body.innerHTML = ''
    h = harness()
  })

  afterEach(() => {
    h.reorder.destroy()
    vi.useRealTimers()
  })

  it('stays a click (a sort) while the pointer moves less than the threshold', () => {
    h.press(400)
    pointer('pointermove', 403)
    expect(h.reorder.view).toBeNull()
    pointer('pointerup', 403)
    expect(h.moves).toEqual([])
  })

  it('grabs the column under the press, with a ghost the header cell’s size', () => {
    h.press(400)
    pointer('pointermove', 380)
    expect(h.reorder.dragging).toBe('date')
    expect(h.reorder.view).toMatchObject({
      label: 'label:date',
      overTarget: true,
      refused: false,
      ghost: { left: 350, top: 0, width: 95, height: HEADER_HEIGHT },
    })
  })

  it('marks the gap after Name for the first slot, and moves the column there on release', () => {
    h.press(400)
    pointer('pointermove', 250)
    expect(h.reorder.view?.line).toEqual({ left: 240, top: 0, height: HEADER_HEIGHT })

    pointer('pointerup', 250)
    expect(h.moves).toEqual([{ column: 'date', toIndex: 0 }])
    expect(h.reorder.view).toBeNull()
    expect(h.reorder.dragging).toBeNull()
  })

  it('treats the pointer over Name as the first slot: Name stays first', () => {
    h.press(330)
    pointer('pointermove', 60)
    pointer('pointerup', 60)
    expect(h.moves).toEqual([{ column: 'size', toIndex: 0 }])
  })

  it('draws no line on a slot that changes nothing, and moves nothing there', () => {
    h.press(260)
    pointer('pointermove', 300)
    expect(h.reorder.view?.line).toBeNull()
    pointer('pointerup', 300)
    expect(h.moves).toEqual([])
  })

  it('marks the end after the last column', () => {
    h.press(260)
    pointer('pointermove', 450)
    expect(h.reorder.view?.line?.left).toBe(465)
    pointer('pointerup', 450)
    expect(h.moves).toEqual([{ column: 'ext', toIndex: 2 }])
  })

  it('cancels a release far off the header row', () => {
    h.press(400)
    pointer('pointermove', 250, 200)
    expect(h.reorder.view).toMatchObject({ overTarget: false, line: null })
    pointer('pointerup', 250, 200)
    expect(h.moves).toEqual([])
  })

  it('forgives a release just below the short header row', () => {
    h.press(400)
    pointer('pointermove', 250, HEADER_HEIGHT + 10)
    pointer('pointerup', 250, HEADER_HEIGHT + 10)
    expect(h.moves).toEqual([{ column: 'date', toIndex: 0 }])
  })

  it('puts everything back on Escape', () => {
    h.press(400)
    pointer('pointermove', 250)
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    expect(h.reorder.view).toBeNull()
    expect(h.reorder.dragging).toBeNull()
    pointer('pointerup', 250)
    expect(h.moves).toEqual([])
  })

  it('swallows the click after a drop, so the drag doesn’t also sort', () => {
    const sorted = vi.fn()
    document.body.addEventListener('click', sorted)
    h.press(400)
    pointer('pointermove', 250)
    pointer('pointerup', 250)
    document.body.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    expect(sorted).not.toHaveBeenCalled()
  })

  it('never grabs Name, a press between the headers, or a lone column', () => {
    h.press(100)
    pointer('pointermove', 400)
    expect(h.reorder.view).toBeNull()
    pointer('pointerup', 400)

    h.press(400, { onGap: true })
    pointer('pointermove', 250)
    expect(h.reorder.view).toBeNull()
    pointer('pointerup', 250)

    h.reorder.destroy()
    document.body.innerHTML = ''
    h = harness({ shown: ['size'] })
    h.press(330)
    pointer('pointermove', 250)
    expect(h.reorder.view).toBeNull()
    expect(h.moves).toEqual([])
  })

  it('does nothing where the columns aren’t the user’s to move', () => {
    h.reorder.destroy()
    document.body.innerHTML = ''
    h = harness({ enabled: false })
    h.press(400)
    pointer('pointermove', 250)
    expect(h.reorder.view).toBeNull()
  })
})
