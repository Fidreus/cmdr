import { describe, it, expect, beforeEach, vi } from 'vitest'
import { resolveDropTarget } from './drop-target-hit-testing'

// jsdom doesn't implement elementsFromPoint; stub it so we can mock per-test
function mockElementFromPoint(el: Element | null) {
  document.elementsFromPoint = vi.fn().mockReturnValue(el ? [el] : [])
}

function getElement(id: string): HTMLElement {
  const el = document.getElementById(id)
  if (!el) throw new Error(`Element #${id} not found`)
  return el
}

describe('resolveDropTarget', () => {
  let leftPane: HTMLDivElement
  let rightPane: HTMLDivElement

  beforeEach(() => {
    document.body.innerHTML = ''

    // Build left pane with a directory row, a file row, and a ".." row
    leftPane = document.createElement('div')
    leftPane.className = 'pane-wrapper'

    const dirEntry = document.createElement('div')
    dirEntry.className = 'file-entry'
    dirEntry.setAttribute('data-drop-target-path', '/Users/test/Documents')
    dirEntry.id = 'left-dir'
    // Add a nested child inside the directory entry
    const nestedSpan = document.createElement('span')
    nestedSpan.className = 'col-name'
    nestedSpan.textContent = 'Documents'
    nestedSpan.id = 'left-dir-name'
    dirEntry.appendChild(nestedSpan)
    leftPane.appendChild(dirEntry)

    const fileEntry = document.createElement('div')
    fileEntry.className = 'file-entry'
    // No data-drop-target-path; it's a file
    fileEntry.id = 'left-file'
    leftPane.appendChild(fileEntry)

    const parentEntry = document.createElement('div')
    parentEntry.className = 'file-entry'
    // ".." entry resolves to the parent folder (a normal folder drop target)
    parentEntry.setAttribute('data-drop-target-path', '/Users/test')
    parentEntry.id = 'left-parent'
    leftPane.appendChild(parentEntry)

    // Pane background area (not inside any file-entry)
    const bgArea = document.createElement('div')
    bgArea.className = 'pane-bg'
    bgArea.id = 'left-bg'
    leftPane.appendChild(bgArea)

    document.body.appendChild(leftPane)

    // Build right pane with one directory
    rightPane = document.createElement('div')
    rightPane.className = 'pane-wrapper'

    const rightDir = document.createElement('div')
    rightDir.className = 'file-entry'
    rightDir.setAttribute('data-drop-target-path', '/Users/test/Downloads')
    rightDir.id = 'right-dir'
    rightPane.appendChild(rightDir)

    document.body.appendChild(rightPane)
  })

  it('returns folder target when cursor is over a directory row', () => {
    const el = getElement('left-dir')
    mockElementFromPoint(el)

    const result = resolveDropTarget(100, 50, leftPane, rightPane)

    expect(result).toEqual({
      type: 'folder',
      path: '/Users/test/Documents',
      element: el,
      paneId: 'left',
    })
  })

  it('walks up from nested child to find .file-entry with data-drop-target-path', () => {
    const nestedEl = getElement('left-dir-name')
    mockElementFromPoint(nestedEl)

    const result = resolveDropTarget(100, 50, leftPane, rightPane)

    expect(result).toEqual({
      type: 'folder',
      path: '/Users/test/Documents',
      element: getElement('left-dir'),
      paneId: 'left',
    })
  })

  it('returns pane target when cursor is over a file row', () => {
    mockElementFromPoint(getElement('left-file'))

    const result = resolveDropTarget(100, 50, leftPane, rightPane)

    expect(result).toEqual({ type: 'pane', paneId: 'left' })
  })

  it('returns a folder target pointing to the parent path when cursor is over ".." entry', () => {
    const el = getElement('left-parent')
    mockElementFromPoint(el)

    const result = resolveDropTarget(100, 50, leftPane, rightPane)

    expect(result).toEqual({
      type: 'folder',
      path: '/Users/test',
      element: el,
      paneId: 'left',
    })
  })

  it('returns pane target when cursor is over pane background', () => {
    mockElementFromPoint(getElement('left-bg'))

    const result = resolveDropTarget(100, 50, leftPane, rightPane)

    expect(result).toEqual({ type: 'pane', paneId: 'left' })
  })

  it('returns folder target in the right pane', () => {
    const el = getElement('right-dir')
    mockElementFromPoint(el)

    const result = resolveDropTarget(500, 50, leftPane, rightPane)

    expect(result).toEqual({
      type: 'folder',
      path: '/Users/test/Downloads',
      element: el,
      paneId: 'right',
    })
  })

  it('returns null when cursor is outside both panes', () => {
    const outsideEl = document.createElement('div')
    document.body.appendChild(outsideEl)
    mockElementFromPoint(outsideEl)

    const result = resolveDropTarget(0, 0, leftPane, rightPane)

    expect(result).toBeNull()
  })

  it('sees through the pane divider’s grab areas to the row beneath', () => {
    const resizer = document.createElement('div')
    resizer.className = 'pane-resizer'
    document.body.appendChild(resizer)
    document.elementsFromPoint = vi.fn().mockReturnValue([resizer, getElement('right-dir')])

    const result = resolveDropTarget(0, 0, leftPane, rightPane)

    expect(result).toMatchObject({ type: 'folder', paneId: 'right' })
  })

  it('returns null when nothing is under the point', () => {
    mockElementFromPoint(null)

    const result = resolveDropTarget(0, 0, leftPane, rightPane)

    expect(result).toBeNull()
  })

  it('handles undefined left pane element', () => {
    const el = getElement('right-dir')
    mockElementFromPoint(el)

    const result = resolveDropTarget(500, 50, undefined, rightPane)

    expect(result).toEqual({
      type: 'folder',
      path: '/Users/test/Downloads',
      element: el,
      paneId: 'right',
    })
  })

  it('returns null when both pane elements are undefined', () => {
    mockElementFromPoint(getElement('left-dir'))

    const result = resolveDropTarget(100, 50, undefined, undefined)

    expect(result).toBeNull()
  })
})

describe('resolveDropTarget over a tab bar', () => {
  let pane: HTMLDivElement

  // As `TabBar.svelte` renders it: tabs with a label inside, the "+" button, and the trailing slot.
  beforeEach(() => {
    document.body.innerHTML = ''
    pane = document.createElement('div')
    pane.innerHTML = `
      <div class="tab-bar" id="bar">
        <div role="tablist" id="gap">
          <button class="tab" id="shown" data-drop-tab-id="t1" aria-selected="true"><span id="shown-label">one</span></button>
          <button class="tab" id="hidden" data-drop-tab-id="t2" aria-selected="false"><span id="hidden-label">two</span></button>
        </div>
        <button class="new-tab-btn" data-no-drop-target><svg id="plus"></svg></button>
        <div class="tab-bar-trailing"><button id="corner">Menu</button></div>
      </div>`
    document.body.appendChild(pane)
  })

  it.each(['left', 'right'] as const)('names an inactive tab, from anything inside it, in the %s pane', (paneId) => {
    mockElementFromPoint(getElement('hidden-label'))
    const [left, right] = paneId === 'left' ? [pane, undefined] : [undefined, pane]
    expect(resolveDropTarget(1, 1, left, right)).toEqual({
      type: 'tab',
      tabId: 't2',
      element: getElement('hidden'),
      paneId,
    })
  })

  it.each([
    ['the active tab, whose folder the pane shows', 'shown-label'],
    ['the gap between tabs', 'gap'],
    ['the rest of the bar', 'bar'],
    ['the controls at the end of the bar', 'corner'],
  ])('names the pane over %s', (_, id) => {
    mockElementFromPoint(getElement(id))
    expect(resolveDropTarget(1, 1, pane, undefined)).toEqual({ type: 'pane', paneId: 'left' })
  })

  it('names nothing over the "+" button', () => {
    mockElementFromPoint(getElement('plus'))
    expect(resolveDropTarget(1, 1, pane, undefined)).toBeNull()
  })
})
