import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest'

const { quickLookState } = vi.hoisted(() => ({ quickLookState: { isOpen: false } }))
vi.mock('#lib/file-explorer/quick-look/quick-look-state.svelte.js', () => ({ quickLookState }))

import { registerFocusHome } from '#lib/ui/focus-restore.js'
import { _resetForTests, initStrandedFocusGuard } from './stranded-focus'

/** The main window's shape: the explorer with a pane list (the home) and the status corner. */
function mountWindow() {
  const explorer = document.createElement('div')
  explorer.className = 'dual-pane-explorer'
  const list = document.createElement('div')
  list.setAttribute('role', 'listbox')
  list.tabIndex = 0
  explorer.appendChild(list)
  const corner = document.createElement('div')
  corner.className = 'status-corner'
  const hourglass = document.createElement('span')
  hourglass.setAttribute('role', 'img')
  hourglass.tabIndex = 0
  corner.appendChild(hourglass)
  document.body.append(explorer, corner)
  const unregister = registerFocusHome({
    root: () => explorer,
    refocus: () => {
      list.focus()
    },
  })
  return { list, hourglass, unregister }
}

describe('stranded-focus guard', () => {
  let hasFocusSpy: MockInstance<() => boolean>
  let unregister: () => void = () => undefined

  beforeEach(() => {
    vi.useFakeTimers()
    document.body.innerHTML = ''
    hasFocusSpy = vi.spyOn(document, 'hasFocus').mockReturnValue(true)
    quickLookState.isOpen = false
    initStrandedFocusGuard()
  })

  afterEach(() => {
    _resetForTests()
    unregister()
    hasFocusSpy.mockRestore()
    vi.useRealTimers()
    document.body.innerHTML = ''
  })

  // Regression: click the corner hourglass, indexing finishes, the hourglass unmounts while
  // focused, and arrows reached no pane until Tab.
  it('puts focus on the pane list when the focused hourglass unmounts', () => {
    const win = mountWindow()
    unregister = win.unregister
    win.hourglass.focus()
    expect(document.activeElement).toBe(win.hourglass)

    // happy-dom fires nothing on removal; WebKit fires `focusout` on the node as it goes.
    win.hourglass.dispatchEvent(new FocusEvent('focusout', { bubbles: true }))
    win.hourglass.remove()
    vi.runAllTimers()

    expect(document.activeElement).toBe(win.list)
  })

  it('rehomes on the next key when the engine fired no focusout for the removal', () => {
    const win = mountWindow()
    unregister = win.unregister
    win.hourglass.focus()
    // Swallow the removal's focusout before the guard sees it: an engine that fires none.
    const swallow = (event: Event): void => {
      event.stopImmediatePropagation()
    }
    window.addEventListener('focusout', swallow, true)
    win.hourglass.remove()
    vi.runAllTimers()
    window.removeEventListener('focusout', swallow, true)
    expect(document.activeElement).toBe(document.body)

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))

    expect(document.activeElement).toBe(win.list)
  })

  it('stays out while a dialog is open', () => {
    const win = mountWindow()
    unregister = win.unregister
    const dialog = document.createElement('div')
    dialog.setAttribute('role', 'dialog')
    const button = document.createElement('button')
    dialog.appendChild(button)
    document.body.appendChild(dialog)
    button.focus()

    button.remove()
    vi.runAllTimers()
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))

    expect(document.activeElement).toBe(document.body)
  })

  it('leaves focus that a closing overlay already restored', () => {
    const win = mountWindow()
    unregister = win.unregister
    const field = document.createElement('input')
    document.body.appendChild(field)
    win.hourglass.focus()
    win.hourglass.remove()
    // The overlay's own restore lands in the same flush, before the guard's task.
    field.focus()
    vi.runAllTimers()

    expect(document.activeElement).toBe(field)
  })

  it('does nothing while Quick Look holds the keys or the window is in the background', () => {
    const win = mountWindow()
    unregister = win.unregister
    quickLookState.isOpen = true
    win.hourglass.focus()
    win.hourglass.remove()
    vi.runAllTimers()
    expect(document.activeElement).toBe(document.body)

    quickLookState.isOpen = false
    hasFocusSpy.mockReturnValue(false)
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))
    expect(document.activeElement).toBe(document.body)
  })

  it('does nothing in a window with no home', () => {
    const button = document.createElement('button')
    document.body.appendChild(button)
    button.focus()
    button.remove()
    vi.runAllTimers()
    expect(document.activeElement).toBe(document.body)
  })
})
