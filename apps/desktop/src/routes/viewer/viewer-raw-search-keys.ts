import { eventMatchesCommand } from '#lib/shortcuts/index.js'

/** What the Hex and Binary views' keys ask of the byte search (`createViewerByteSearch`). */
export interface RawSearchKeyTarget {
  readonly searchVisible: boolean
  readonly searchStatus: string
  readonly hexInput: boolean
  openSearch: () => void
  closeSearch: () => void
  stopSearch: () => void
  findNext: () => void
  findPrev: () => void
  toggleHexInput: () => void
  toggleCaseSensitive: () => void
}

/**
 * The byte search's keys in the Hex and Binary views, where the text view's keyboard
 * (`viewer-keyboard.ts`) doesn't run. ⌘F opens the bar; while it's open, Enter and ⇧Enter
 * step through the matches, ⌘⌥X and ⌘⌥C flip its toggles (case only for a text query, as the
 * disabled button says), and Escape stops a running search or else closes the bar. The same
 * keys as the text view's bar, answered whatever has focus. Returns `true` when the key was the
 * search's, for the caller to `preventDefault`; Escape with the bar closed isn't, so it still
 * closes the window.
 */
export function handleRawSearchKey(e: KeyboardEvent, search: RawSearchKeyTarget): boolean {
  if (eventMatchesCommand(e, 'viewer.search')) {
    search.openSearch()
    return true
  }
  if (!search.searchVisible) return false
  if (eventMatchesCommand(e, 'viewer.toggleSearchHex')) {
    search.toggleHexInput()
    return true
  }
  if (eventMatchesCommand(e, 'viewer.toggleSearchCase')) {
    if (!search.hexInput) search.toggleCaseSensitive()
    return true
  }
  if (e.metaKey || e.ctrlKey || e.altKey) return false
  // Switch on the key, then read Shift: the shape `cmdr/no-raw-key-match` asks for.
  switch (e.key) {
    case 'Enter':
      if (e.shiftKey) search.findPrev()
      else search.findNext()
      return true
    case 'Escape':
      if (search.searchStatus === 'running') search.stopSearch()
      else search.closeSearch()
      return true
    default:
      return false
  }
}
