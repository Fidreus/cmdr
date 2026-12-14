import { tick, untrack } from 'svelte'
import { tString } from '#lib/intl/messages.svelte.js'
import { stepMatchIndex } from '#lib/ui/find-bar.js'
import {
  viewerByteSearchPoll,
  viewerByteSearchStart,
  viewerSearchCancel,
  type ByteQuery,
  type ViewerSearchStatus,
} from '#lib/tauri-commands/index.js'
import type { FileEncoding } from '#lib/ipc/bindings.js'
import { byteQueryProblemMessage } from './byte-query-problem'
import type { RawMatches } from './raw-byte-view'
import type { ViewerSearchUiStatus } from './viewer-search.svelte'

const SEARCH_POLL_INTERVAL = 100
const SEARCH_DEBOUNCE = 100

interface ByteSearchDeps {
  getSessionId: () => string
  getTotalBytes: () => number
  /** The session's encoding: a text query is matched as the bytes it takes in it. */
  getEncoding: () => FileEncoding
  /** How the toolbar's encoding picker names an encoding. */
  encodingLabel: (encoding: FileEncoding) => string
  /** The text search's remembered case choice: one ⌘⌥C rules both bars. */
  getCaseSensitive: () => boolean
  /** Flips (and remembers) that choice. */
  toggleCaseSensitive: () => void
  /** Brings a match's row into view (`RawByteView.revealOffset`). */
  revealOffset: (offset: number) => void
  /** Hands keyboard focus back to the view when the bar closes, so its keys page again. */
  focusView: () => void
}

/**
 * The Hex and Binary views' search: a query of hex digit pairs or text, run over the file's
 * original bytes by the backend (`viewer_byte_search_*`), polled like the text search, and
 * stepped match by match. Its fields mirror `createViewerSearch`'s so the one
 * `ViewerSearchBar` draws either; `kind` tells them apart.
 */
export function createViewerByteSearch(deps: ByteSearchDeps) {
  let searchVisible = $state(false)
  let searchQuery = $state('')
  /** Whether the query is hex digit pairs (`0x`) or text. Hex by default: it's the Hex view's own language. */
  let hexInput = $state(true)
  /** Where each match starts, ascending. Raw: only ever replaced whole. */
  let searchMatches = $state.raw<number[]>([])
  let patternLength = $state(0)
  let currentMatchIndex = $state(-1)
  let searchStatus = $state<ViewerSearchUiStatus>('idle')
  let searchError = $state<string | null>(null)
  let searchProgress = $state(0)
  let searchLimitReached = $state(false)
  let searchInputRef: HTMLInputElement | undefined = $state()
  let pollTimer: ReturnType<typeof setInterval> | undefined
  let debounceTimer: ReturnType<typeof setTimeout> | undefined
  /** Bumped by every start and stop, so an answer for a search the user moved past is dropped. */
  let generation = 0

  const matches = $derived.by<RawMatches | null>(() =>
    searchVisible && searchMatches.length > 0
      ? { offsets: searchMatches, length: patternLength, current: currentMatchIndex }
      : null,
  )

  const placeholder = $derived.by(() =>
    hexInput
      ? tString('viewer.search.hexPlaceholder')
      : tString('viewer.search.bytesTextPlaceholder', { encoding: deps.encodingLabel(deps.getEncoding()) }),
  )

  function currentQuery(query: string): ByteQuery {
    return hexInput
      ? { kind: 'hex', digits: query }
      : { kind: 'text', text: query, caseSensitive: deps.getCaseSensitive() }
  }

  function stopPoll() {
    if (pollTimer) {
      clearInterval(pollTimer)
      pollTimer = undefined
    }
  }

  function clearResults() {
    searchMatches = []
    currentMatchIndex = -1
    patternLength = 0
    searchProgress = 0
    searchLimitReached = false
    searchError = null
  }

  function applyStatus(status: ViewerSearchStatus) {
    // A byte search never answers `invalidQuery`: its query problems come back typed from the start.
    searchStatus = status.status === 'invalidQuery' ? 'idle' : status.status
  }

  async function pollTick(sessionId: string, mine: number) {
    try {
      const result = await viewerByteSearchPoll(sessionId, searchMatches.length)
      if (mine !== generation) return
      if (result.newOffsets.length > 0) searchMatches = searchMatches.concat(result.newOffsets)
      const totalBytes = deps.getTotalBytes()
      searchProgress = totalBytes > 0 ? result.bytesScanned / totalBytes : 0
      searchLimitReached = result.matchLimitReached
      if (currentMatchIndex === -1 && searchMatches.length > 0) {
        currentMatchIndex = 0
        deps.revealOffset(searchMatches[0])
      }
      applyStatus(result.status)
      if (result.status.status !== 'running') stopPoll()
    } catch {
      if (mine !== generation) return
      stopPoll()
      searchStatus = 'idle'
    }
  }

  async function startSearch(query: string) {
    const sessionId = deps.getSessionId()
    if (!sessionId) return
    const mine = ++generation
    stopPoll()
    clearResults()
    searchStatus = 'running'
    try {
      const started = await viewerByteSearchStart(sessionId, currentQuery(query))
      if (mine !== generation) return
      if (started.kind === 'refused') {
        searchStatus = 'invalidQuery'
        searchError = byteQueryProblemMessage(started.problem, deps.encodingLabel)
        return
      }
      patternLength = started.patternLength
      pollTimer = setInterval(() => {
        void pollTick(sessionId, mine)
      }, SEARCH_POLL_INTERVAL)
    } catch {
      if (mine === generation) searchStatus = 'idle'
    }
  }

  /** Cancels the backend search (if any) and forgets what it found. */
  function cancelSearch() {
    generation++
    stopPoll()
    const sessionId = deps.getSessionId()
    if (sessionId) viewerSearchCancel(sessionId).catch(() => {})
    searchStatus = 'idle'
    clearResults()
  }

  /** Stop: the scan ends, the matches found so far stay to step through. */
  function stopSearch() {
    generation++
    stopPoll()
    const sessionId = deps.getSessionId()
    if (sessionId) viewerSearchCancel(sessionId).catch(() => {})
    searchStatus = 'cancelled'
  }

  function openSearch() {
    searchVisible = true
    void tick().then(() => {
      searchInputRef?.focus()
      searchInputRef?.select()
    })
  }

  function closeSearch() {
    if (debounceTimer) clearTimeout(debounceTimer)
    // The bar held focus, and a removed input leaves it nowhere.
    if (searchVisible) deps.focusView()
    searchVisible = false
    searchQuery = ''
    cancelSearch()
  }

  function toggleHexInput() {
    hexInput = !hexInput
  }

  function step(direction: 'next' | 'previous') {
    if (searchMatches.length === 0) return
    currentMatchIndex = stepMatchIndex(currentMatchIndex, searchMatches.length, direction)
    deps.revealOffset(searchMatches[currentMatchIndex])
  }

  /**
   * Re-runs the search, debounced, when the query, the input kind, or (for text) the case
   * choice changes. The page calls it from an `$effect` while a raw view shows.
   */
  function runDebounceEffect() {
    // eslint-disable-next-line @typescript-eslint/no-unused-expressions -- read the toggle so the $effect re-runs when it changes
    hexInput
    // The case choice only matters for text, but a flip re-runs either way, as the text bar does.
    deps.getCaseSensitive()
    const query = searchQuery
    if (debounceTimer) clearTimeout(debounceTimer)
    // A hex query of only spaces is nothing typed yet; text spaces are a real query.
    const typed = hexInput ? query.trim() !== '' : query !== ''
    if (!typed || !searchVisible) {
      // Untracked: the effect must not re-run on the state it clears here.
      untrack(() => {
        if (searchStatus !== 'idle' || searchMatches.length > 0) cancelSearch()
      })
      return
    }
    debounceTimer = setTimeout(() => {
      void startSearch(query)
    }, SEARCH_DEBOUNCE)
  }

  function destroy() {
    generation++
    stopPoll()
    if (debounceTimer) clearTimeout(debounceTimer)
  }

  return {
    kind: 'bytes' as const,
    get searchVisible() {
      return searchVisible
    },
    get searchQuery() {
      return searchQuery
    },
    set searchQuery(v: string) {
      searchQuery = v
    },
    get hexInput() {
      return hexInput
    },
    get placeholder() {
      return placeholder
    },
    get searchMatches() {
      return searchMatches
    },
    /** The matches as `RawByteView` marks them, or `null` with none to show. */
    get matches() {
      return matches
    },
    get currentMatchIndex() {
      return currentMatchIndex
    },
    get searchStatus() {
      return searchStatus
    },
    get searchError() {
      return searchError
    },
    get searchProgress() {
      return searchProgress
    },
    get searchLimitReached() {
      return searchLimitReached
    },
    get caseSensitive() {
      return deps.getCaseSensitive()
    },
    get searchInputRef() {
      return searchInputRef
    },
    set searchInputRef(v: HTMLInputElement | undefined) {
      searchInputRef = v
    },
    openSearch,
    closeSearch,
    stopSearch,
    toggleHexInput,
    toggleCaseSensitive: () => {
      deps.toggleCaseSensitive()
    },
    findNext: () => {
      step('next')
    },
    findPrev: () => {
      step('previous')
    },
    runDebounceEffect,
    destroy,
  }
}
