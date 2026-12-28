/**
 * Spring-loading: a drag held over an inactive tab opens it, as Finder's folders and Safari's tabs
 * do, so the person can drop on a folder inside. One timer, for the tab under the cursor.
 *
 * It counts from the moment the drag reached the tab, ❌ never from the last event: whether the OS
 * keeps sending `over` for a still cursor differs, so a repeat of the same tab changes nothing.
 */

import type { TabId } from '../tabs/tab-types'

/** How long a drag holds still on a tab before it opens. Long enough to pass over the bar without opening any. */
export const TAB_SPRING_DELAY_MS = 800

/** The tab under a drag. */
export interface HoveredTab {
  paneId: 'left' | 'right'
  tabId: TabId
}

export interface TabSpring {
  /** The drag is over `tab`, or over no inactive tab (`null`). Safe to call on every drag event. */
  hover: (tab: HoveredTab | null) => void
  /** The drag dropped, left, or ended: nothing opens after this. */
  cancel: () => void
}

/** `open` runs once per stay on a tab, and decides then whether the tab may open. */
export function createTabSpring(open: (tab: HoveredTab) => void): TabSpring {
  let hovered: HoveredTab | null = null
  let timer: ReturnType<typeof setTimeout> | undefined

  function cancel(): void {
    clearTimeout(timer)
    timer = undefined
    hovered = null
  }

  return {
    hover(tab) {
      if (tab && tab.paneId === hovered?.paneId && tab.tabId === hovered.tabId) return
      cancel()
      if (!tab) return
      hovered = tab
      timer = setTimeout(() => {
        open(tab)
      }, TAB_SPRING_DELAY_MS)
    },
    cancel,
  }
}
