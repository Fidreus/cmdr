/**
 * One Synchronize folders dialog's session, from the frontend: the two folders, the mode and
 * options, the walk and content-pass progress, the show filters and their counts, the grid
 * (`sync-grid.svelte.ts`), per-row actions, the review, Start, and the saved profiles.
 *
 * Every decision is the backend's (`src-tauri/src/sync/`, `crates/cmdr-sync`): what a pair is,
 * what each mode may do (a refused action comes back typed), what the guards stop. This holds what
 * the backend can't know (the person's options as typed, the cursor and selection, which step
 * shows) and sends each change through as it happens.
 *
 * - **Options apply at once, newest wins.** A change while a walk or pass runs cancels it first;
 *   an answer to an older change is dropped (`optionsGeneration`).
 * - **The first walk ends in `ready` or `failed`.** A side the backend can't read is `failed` with
 *   its typed error, shown in the list's place; anything later is a `notice` above the list.
 * - **Closing ends the session**: a running job is cancelled, then `sync_close`. An open still on
 *   its way when the dialog closes is closed when it lands.
 */

import {
  deleteSyncProfile,
  getSyncProfiles,
  moveSyncProfile,
  onSyncContentProgress,
  onSyncWalkProgress,
  renameSyncProfile,
  saveSyncProfile,
  syncCancel,
  syncClose,
  syncCompareContents,
  syncOpen,
  syncResetAction,
  syncSetAction,
  syncSetExpanded,
  syncSetFilters,
  syncSetOptions,
  syncStart,
  syncSummary,
  syncWaitReady,
  type CompareOptions,
  type PlanAction,
  type ProfileMove,
  type ProfileSaveRefusal,
  type SyncContentProgress,
  type SyncCounts,
  type SyncError,
  type SyncLocation,
  type SyncMode,
  type SyncProfile,
  type SyncReady,
  type SyncResult,
  type SyncReview,
  type SyncRow,
  type SyncShowFilters,
  type SyncSide,
  type SyncStartedAnswer,
  type SyncWalkProgress,
} from '#lib/tauri-commands/sync.js'
import type { Initiator } from '#lib/tauri-commands/index.js'
import { joinPath } from '#lib/path/grammar.js'
import type { CompareInput } from '#lib/file-compare/compare-inputs.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { createSyncGrid, type SyncGrid } from './sync-grid.svelte'
import { formatNameFilter, parseNameFilter } from './name-filter'
import { isFilePair } from './row-menu'
import { modeSwitchedText, problemText, refusalText } from './sync-labels'
import type { SyncDialogRequest } from './sync-trigger.svelte'

const log = getAppLogger('sync')

/** How long the filter field rests before its patterns are sent. */
export const FILTER_DEBOUNCE_MS = 300

/** The options a fresh dialog starts with, beside what the request and the panes say. */
export const DEFAULT_OPTIONS: Required<CompareOptions> = {
  by: 'dateAndSize',
  toleranceSecs: 2,
  ignoreHourShift: false,
  timeOffsetSecs: 0,
  subfolders: true,
  includeHidden: false,
  filter: { include: [], exclude: [] },
}

/** Everything shows, as Total Commander opens. */
export const ALL_FILTERS: SyncShowFilters = {
  leftToRight: true,
  equal: true,
  differs: true,
  rightToLeft: true,
  duplicates: true,
  singles: true,
}

export type SyncPhase = 'opening' | 'walking' | 'comparing' | 'ready' | 'failed'
export type SyncStep = 'grid' | 'review'

/**
 * What a row key asks for; the state turns it into each row's `PlanAction`. `cycle` is a click on
 * a row's arrow (or C): the lead row's next choice (`SyncRow.choices`), which the selection takes too.
 */
export type RowActionKind = 'copyToRight' | 'copyToLeft' | 'delete' | 'skip' | 'reset' | 'reverse' | 'cycle'

/** What an action did, for the dialog's announcement. */
export interface RowActionOutcome {
  /** Rows whose action changed. */
  applied: number
  /** The action they took, for the words; `null` when a reset put each back to its own plan. */
  action: PlanAction | null
  /** Why a row kept its action, worded; the first refusal when several were refused. */
  refusal: string | null
  /** The mode a pick switched the session to (the backend's `modeChanged`), worded with the plan's counts. */
  switched: string | null
}

export interface SyncStateInit {
  request: SyncDialogRequest
  /** The pane's "show hidden files", the Hidden files box's start. */
  includeHiddenDefault: boolean
  /** `fileOperations.progressUpdateInterval`, read at Start. */
  progressIntervalMs: () => number
}

/** Per side, the walk's latest totals. */
export type WalkTotals = Record<SyncSide, SyncWalkProgress | null>

function sameLocation(a: SyncLocation | null | undefined, b: SyncLocation): boolean {
  return a !== null && a !== undefined && a.volumeId === b.volumeId && a.path === b.path
}

/** A copy the other way; a delete becomes a copy of what it would have deleted. */
const REVERSED: Partial<Record<PlanAction, PlanAction>> = {
  copyToRight: 'copyToLeft',
  copyToLeft: 'copyToRight',
  deleteLeft: 'copyToRight',
  deleteRight: 'copyToLeft',
}

/** What a row key means for one row, or `null` where it means nothing there. */
export function actionFor(
  kind: Exclude<RowActionKind, 'reset' | 'skip' | 'cycle'>,
  row: SyncRow,
  mode: SyncMode,
): PlanAction | null {
  switch (kind) {
    case 'copyToRight':
    case 'copyToLeft':
      return kind
    case 'delete':
      // The side that has it; on both sides, the side a mirror writes (the backend refuses the rest).
      if (row.right !== null && (row.left === null || mode === 'mirrorRight')) return 'deleteRight'
      if (row.left !== null && row.right === null) return 'deleteLeft'
      return 'deleteRight'
    case 'reverse':
      return REVERSED[row.action] ?? null
  }
}

/** How one row key goes out: its kind for every target row, and what the lead row settled. */
interface LeadPlan {
  kind: RowActionKind
  /** Space on a skipped row (or a cycle back to the plan) puts the targets back to the plan. */
  skipToReset: boolean
  /** A cycle's action: the lead row's next choice. */
  cycleTo: PlanAction | null
}

/** A row's refusal as the line above the list says it. */
function wordedRefusal(error: SyncError): string {
  return error.type === 'actionRefused' ? refusalText(error.refusal) : problemText(error)
}

/** Whether a row's page generation is the loop's: its page's, or the one a mode switch moved it to. */
function sameComparison(row: number | undefined, page: number | undefined, send: number): boolean {
  return row !== undefined && (row === page || row === send)
}

/** What sending one row key to its targets came to. */
interface Sent {
  outcome: RowActionOutcome
  stale: boolean
  switchedTo: SyncMode | null
}

/**
 * What a row key means given its lead row (the clicked or cursor row), or `null` when it means
 * nothing there. Space on a skipped row resets; a cycle takes the lead's next choice, and its
 * plan's own action is a reset.
 */
function leadPlanOf(kind: RowActionKind, lead: SyncRow | undefined): LeadPlan | null {
  if (kind !== 'cycle') {
    return { kind, skipToReset: kind === 'skip' && lead?.action === 'skip' && lead.userChanged, cycleTo: null }
  }
  const next = lead?.choices[1]
  if (lead === undefined || next === undefined) return null
  if (next === lead.defaultAction) return { kind: 'reset', skipToReset: true, cycleTo: null }
  return { kind, skipToReset: false, cycleTo: next }
}

export function createSyncState({ request, includeHiddenDefault, progressIntervalMs }: SyncStateInit) {
  let left = $state.raw<SyncLocation>(request.left)
  let right = $state.raw<SyncLocation>(request.right)
  let mode = $state<SyncMode>(request.mode ?? 'compareOnly')
  let options = $state.raw<Required<CompareOptions>>({
    ...DEFAULT_OPTIONS,
    includeHidden: includeHiddenDefault,
    ...request.options,
    filter: { ...DEFAULT_OPTIONS.filter, ...request.options?.filter },
  })
  let filterText = $state(formatNameFilter(options.filter))
  let filters = $state.raw<SyncShowFilters>(ALL_FILTERS)

  let sessionId = $state<string | null>(null)
  let phase = $state<SyncPhase>('opening')
  let failure = $state.raw<SyncError | null>(null)
  let notice = $state<string | null>(null)
  /** What the last pick switched (the mode and the new plan's counts): not a problem, so not a `notice`. */
  let modeNote = $state<string | null>(null)
  let walk = $state.raw<WalkTotals>({ left: null, right: null })
  let content = $state.raw<SyncContentProgress | null>(null)
  let counts = $state.raw<SyncCounts | null>(null)
  let review = $state.raw<SyncReview | null>(null)
  let step = $state<SyncStep>('grid')
  let starting = $state(false)
  let edited = $state(false)
  let profiles = $state.raw<SyncProfile[]>([])
  let loadedProfileId = $state<string | null>(null)

  let optionsGeneration = 0
  let filterTimer: ReturnType<typeof setTimeout> | undefined
  let disposed = false
  const unlisteners: (() => void)[] = []

  const grid: SyncGrid = createSyncGrid({
    sessionId: () => sessionId,
    onError: (error) => {
      notice = problemText(error)
    },
  })

  function follow(subscribe: Promise<() => void>): void {
    subscribe
      .then((stop) => {
        if (disposed) stop()
        else unlisteners.push(stop)
      })
      .catch((error: unknown) => {
        log.warn("Couldn't follow the sync progress: {error}", { error })
      })
  }

  follow(
    onSyncWalkProgress((progress) => {
      if (progress.sessionId === sessionId) walk = { ...walk, [progress.side]: progress }
    }),
  )
  follow(
    onSyncContentProgress((progress) => {
      if (progress.sessionId === sessionId) content = progress.done ? null : progress
    }),
  )

  const working = $derived(phase === 'opening' || phase === 'walking' || phase === 'comparing')

  function adopt(ready: SyncReady): void {
    counts = ready.counts
    review = ready.review
    grid.reset(ready.totalRows)
    phase = 'ready'
    failure = null
  }

  /** A call that threw instead of answering typed (the IPC bridge itself): log it, say so. */
  function caught(what: string, error: unknown): void {
    log.warn("Synchronize folders couldn't {what}: {error}", { what, error })
    notice = problemText({ type: 'internal', detail: '' })
  }

  /** A job's answer: adopt it, or say why not. A cancel keeps what was there. */
  function landed(answer: SyncResult<SyncReady>, firstWalk: boolean): void {
    if (answer.ok) {
      adopt(answer.value)
      return
    }
    if (answer.error.type === 'cancelled' && !firstWalk) {
      phase = 'ready'
      void reread()
      return
    }
    if (firstWalk || answer.error.type === 'notReady') {
      phase = 'failed'
      failure = answer.error
      return
    }
    phase = 'ready'
    notice = problemText(answer.error)
  }

  /** The counts and the grid as they stand, after a cancelled pass that kept what it settled. */
  async function reread(): Promise<void> {
    const id = sessionId
    if (id === null) return
    const view = await syncSetFilters(id, filters)
    if (!view.ok || disposed || id !== sessionId) return
    counts = view.value.counts
    grid.reset(view.value.totalRows)
    await refreshReview()
  }

  /** The content pass for every pair whose sizes match, once a content comparison landed. */
  async function compareContents(): Promise<void> {
    const id = sessionId
    if (id === null || working) return
    phase = 'comparing'
    try {
      const answer = await syncCompareContents(id)
      if (disposed || id !== sessionId) return
      content = null
      landed(answer, false)
    } catch (error: unknown) {
      phase = 'ready'
      caught('compare contents', error)
    }
  }

  async function settle(answer: SyncResult<SyncReady>, id: string, firstWalk: boolean): Promise<void> {
    if (disposed || id !== sessionId) return
    landed(answer, firstWalk)
    if (!answer.ok) return
    // Filters survive a re-compare, not a new session: a fresh one shows everything.
    if (firstWalk && !sameFilters(filters, ALL_FILTERS)) await applyFilters()
    if (options.by === 'content' && answer.value.counts.contentPending > 0) await compareContents()
  }

  /** Opens a session on the current folders and options, closing any before it. */
  async function open(): Promise<void> {
    endSession()
    phase = 'opening'
    failure = null
    notice = null
    modeNote = null
    walk = { left: null, right: null }
    counts = null
    review = null
    step = 'grid'
    grid.reset(0)
    const generation = ++optionsGeneration
    try {
      const opened = await syncOpen(left, right, mode, options)
      if (!opened.ok) {
        if (generation === optionsGeneration && !disposed) {
          phase = 'failed'
          failure = opened.error
        }
        return
      }
      const id = opened.value.sessionId
      if (disposed || generation !== optionsGeneration) {
        void syncClose(id)
        return
      }
      sessionId = id
      phase = 'walking'
      await settle(await syncWaitReady(id), id, true)
    } catch (error: unknown) {
      phase = 'failed'
      failure = { type: 'internal', detail: '' }
      caught('open', error)
    }
  }

  function endSession(): void {
    const id = sessionId
    sessionId = null
    if (id === null) return
    void (async () => {
      try {
        await syncCancel(id)
        await syncClose(id)
      } catch (error: unknown) {
        log.debug("Couldn't end sync session {id}: {error}", { id, error })
      }
    })()
  }

  /** Sends the mode and options; newest wins, and a running job is cancelled first. */
  async function applyOptions(): Promise<void> {
    const id = sessionId
    const generation = ++optionsGeneration
    if (id === null) {
      // The first open is on its way (or failed): open again on what's set now.
      if (phase === 'failed') await open()
      return
    }
    notice = null
    modeNote = null
    try {
      if (working) await syncCancel(id)
      phase = 'walking'
      let answer = await syncSetOptions(id, mode, options)
      if (!answer.ok && answer.error.type === 'busy') {
        await syncWaitReady(id)
        answer = await syncSetOptions(id, mode, options)
      }
      if (generation !== optionsGeneration) return
      await settle(answer, id, false)
    } catch (error: unknown) {
      if (generation === optionsGeneration) phase = 'ready'
      caught('apply the options', error)
    }
  }

  function setOptions(patch: Partial<CompareOptions>): void {
    options = { ...options, ...patch }
    edited = true
    void applyOptions()
  }

  function sameFilters(a: SyncShowFilters, b: SyncShowFilters): boolean {
    return (Object.keys(a) as (keyof SyncShowFilters)[]).every((key) => a[key] === b[key])
  }

  async function applyFilters(): Promise<void> {
    const id = sessionId
    if (id === null || counts === null) return
    const view = await syncSetFilters(id, filters)
    if (disposed || id !== sessionId) return
    if (!view.ok) {
      notice = problemText(view.error)
      return
    }
    counts = view.value.counts
    grid.reset(view.value.totalRows)
  }

  async function refreshReview(): Promise<void> {
    const id = sessionId
    if (id === null) return
    const answer = await syncSummary(id)
    if (disposed || id !== sessionId) return
    if (answer.ok) review = answer.value
  }

  /** One row's change, through the backend's rules, named by the comparison its id came from. */
  async function actOn(row: SyncRow, plan: LeadPlan, id: string, generation: number) {
    const { kind } = plan
    if (kind === 'reset' || (kind === 'skip' && plan.skipToReset)) {
      return { taken: row.userChanged ? await syncResetAction(id, generation, row.itemId) : null, action: null }
    }
    const action = kind === 'skip' ? 'skip' : kind === 'cycle' ? plan.cycleTo : actionFor(kind, row, mode)
    if (action === null || action === row.action) return { taken: null, action }
    return { taken: await syncSetAction(id, generation, row.itemId, action), action }
  }

  /**
   * Sends `plan` to every row at `indexes`. Every row of one action belongs to one comparison: a
   * row from another (the rows were rebuilt under the loop) stops it, as the backend's stale
   * answer does. A pick that switched the mode bumped the generation itself (the ids still name
   * the same pairs), so the rest go out under the new one.
   */
  async function sendAll(indexes: number[], plan: LeadPlan, id: string): Promise<Sent> {
    const sent: Sent = {
      outcome: { applied: 0, action: null, refusal: null, switched: null },
      stale: false,
      switchedTo: null,
    }
    // The generation the rows' page carried, and the one the next pick goes out under.
    let page: number | undefined
    let send: number | undefined
    for (const index of indexes) {
      const row = await grid.ensureRow(index)
      const rowGeneration = row === undefined ? undefined : grid.generationOf(row.itemId)
      if (row === undefined) continue
      page ??= rowGeneration
      send ??= rowGeneration
      if (send === undefined || !sameComparison(rowGeneration, page, send)) {
        sent.stale = true
        break
      }
      const { taken, action } = await actOn(row, plan, id, send)
      if (taken === null) continue
      if (taken.ok) {
        sent.outcome.applied++
        sent.outcome.action = action
        send = taken.value.generation
        if (taken.value.modeChanged) sent.switchedTo = taken.value.mode
        continue
      }
      sent.stale = taken.error.type === 'staleRows'
      if (sent.stale) break
      sent.outcome.refusal ??= wordedRefusal(taken.error)
    }
    return sent
  }

  async function act(kind: RowActionKind, lead?: number): Promise<RowActionOutcome> {
    const id = sessionId
    if (id === null || phase !== 'ready') return { applied: 0, action: null, refusal: null, switched: null }
    const indexes = grid.targetIndexes()
    const plan = leadPlanOf(kind, await grid.ensureRow(lead ?? grid.cursorIndex))
    if (plan === null) return { applied: 0, action: null, refusal: null, switched: null }
    const { outcome, stale, switchedTo } = await sendAll(indexes, plan, id)
    if (disposed || id !== sessionId) return outcome
    if (switchedTo !== null) {
      // The backend switched (and keeps) the mode: the control follows, no re-plan from here.
      mode = switchedTo
      edited = true
    }
    if (stale) {
      // The comparison was redone under the loop: show the rows as they are now, and say the
      // rest weren't changed.
      outcome.refusal = problemText({ type: 'staleRows' })
      notice = outcome.refusal
      edited ||= outcome.applied > 0
      await reread()
      return outcome
    }
    notice = outcome.refusal
    modeNote = null
    if (outcome.applied === 0) return outcome
    edited = true
    grid.invalidate()
    await refreshReview()
    if (switchedTo !== null && review !== null) {
      outcome.switched = modeSwitchedText(switchedTo, review.summary)
      modeNote = outcome.switched
    }
    return outcome
  }

  async function setExpanded(row: SyncRow, expanded: boolean): Promise<void> {
    const id = sessionId
    const generation = grid.generationOf(row.itemId)
    if (id === null || generation === undefined || !row.isFolder || row.expanded === expanded) return
    const view = await syncSetExpanded(id, generation, row.itemId, expanded)
    if (disposed || id !== sessionId) return
    if (view.ok) grid.reset(view.value.totalRows)
    else {
      notice = problemText(view.error)
      if (view.error.type === 'staleRows') await reread()
    }
  }

  /** The full path of row `index`'s entry on `side`, or `null` when that side has no file there. */
  async function pathOf(index: number, side: SyncSide): Promise<string | null> {
    const row = await grid.ensureRow(index)
    const entry = row?.[side]
    if (row === undefined || entry === null || entry === undefined || entry.kind === 'dir') return null
    const names = [entry.name]
    let depth = row.depth
    for (let at = index - 1; at >= 0 && depth > 0; at--) {
      const above = await grid.ensureRow(at)
      if (above === undefined) return null
      if (above.depth >= depth) continue
      names.unshift(above[side]?.name ?? above.name)
      depth = above.depth
    }
    const root = side === 'left' ? left.path : right.path
    return names.reduce(joinPath, root)
  }

  /**
   * Row `index`'s two files as Compare by content takes them, each with its own side's volume and
   * spelling, or `null` unless both sides hold a file.
   */
  async function compareInputsOf(index: number): Promise<{ left: CompareInput; right: CompareInput } | null> {
    const row = await grid.ensureRow(index)
    if (row === undefined || !isFilePair(row)) return null
    const leftPath = await pathOf(index, 'left')
    const rightPath = await pathOf(index, 'right')
    if (leftPath === null || rightPath === null) return null
    return { left: { path: leftPath, volumeId: left.volumeId }, right: { path: rightPath, volumeId: right.volumeId } }
  }

  async function start(): Promise<SyncStartedAnswer | null> {
    const id = sessionId
    if (id === null || starting || phase !== 'ready') return null
    starting = true
    notice = null
    const initiator: Initiator = request.initiator === 'agent' && edited ? 'agentEdited' : request.initiator
    try {
      const answer = await syncStart(id, initiator, progressIntervalMs())
      if (answer.ok) return answer.value
      if (answer.error.type === 'reviewChanged') {
        // Something the run depends on changed since this review: show the new one, not a run.
        review = answer.error.review
        step = 'review'
      }
      if (answer.error.type === 'guardRefused' && review !== null) {
        review = { ...review, guards: { ...review.guards, refusals: answer.error.refusals } }
      }
      notice = problemText(answer.error)
      return null
    } catch (error: unknown) {
      caught('start', error)
      return null
    } finally {
      starting = false
    }
  }

  function profileFromHere(id: string, name: string): SyncProfile {
    return { id, name, left, right, mode, options }
  }

  async function loadProfiles(): Promise<void> {
    try {
      profiles = await getSyncProfiles()
    } catch (error: unknown) {
      log.warn("Couldn't read the sync profiles: {error}", { error })
    }
  }

  return {
    grid,
    get left() {
      return left
    },
    get right() {
      return right
    },
    get mode() {
      return mode
    },
    get options() {
      return options
    },
    get filterText() {
      return filterText
    },
    get filters() {
      return filters
    },
    get sessionId() {
      return sessionId
    },
    get phase() {
      return phase
    },
    get working() {
      return working
    },
    get failure() {
      return failure
    },
    get notice() {
      return notice
    },
    get modeNote() {
      return modeNote
    },
    get walk() {
      return walk
    },
    get content() {
      return content
    },
    get counts() {
      return counts
    },
    get review() {
      return review
    },
    get step() {
      return step
    },
    get starting() {
      return starting
    },
    get edited() {
      return edited
    },
    get profiles() {
      return profiles
    },
    get loadedProfileId() {
      return loadedProfileId
    },
    open,
    compareContents,
    applyOptions,
    setMode(next: SyncMode) {
      if (next === mode) return
      mode = next
      modeNote = null
      edited = true
      void applyOptions()
    },
    setOptions,
    setFilterText(text: string) {
      filterText = text
      clearTimeout(filterTimer)
      filterTimer = setTimeout(() => {
        setOptions({ filter: parseNameFilter(filterText) })
      }, FILTER_DEBOUNCE_MS)
    },
    async toggleFilter(key: keyof SyncShowFilters) {
      filters = { ...filters, [key]: !filters[key] }
      await applyFilters()
    },
    /** Reads both folders again from scratch. */
    compareAgain: open,
    async stop() {
      const id = sessionId
      if (id !== null && working) await syncCancel(id)
    },
    async swapSides() {
      ;[left, right] = [right, left]
      await open()
    },
    act,
    setExpanded,
    pathOf,
    compareInputsOf,
    async goToReview() {
      if (phase !== 'ready' || mode === 'compareOnly') return
      await refreshReview()
      if (!disposed) step = 'review'
    },
    backToGrid() {
      step = 'grid'
      notice = null
    },
    start,
    loadProfiles,
    profileNamed(name: string): SyncProfile | undefined {
      const folded = name.trim().toLowerCase()
      return profiles.find((profile) => profile.name.toLowerCase() === folded)
    },
    /** Saves the folders and options under `name` (over the one with that name). */
    async saveProfile(name: string): Promise<ProfileSaveRefusal | null> {
      const trimmed = name.trim()
      const existing = profiles.find((profile) => profile.name.toLowerCase() === trimmed.toLowerCase())
      const profile = profileFromHere(existing?.id ?? crypto.randomUUID(), trimmed)
      const answer = await saveSyncProfile(profile)
      if (!answer.ok) return answer.error
      profiles = answer.value
      loadedProfileId = profile.id
      return null
    },
    async updateProfile(id: string) {
      const named = profiles.find((profile) => profile.id === id)
      if (named === undefined) return
      const answer = await saveSyncProfile(profileFromHere(id, named.name))
      if (answer.ok) profiles = answer.value
    },
    async loadProfile(id: string) {
      const profile = profiles.find((candidate) => candidate.id === id)
      if (profile === undefined) return
      loadedProfileId = id
      mode = profile.mode
      options = {
        ...DEFAULT_OPTIONS,
        ...profile.options,
        filter: { ...DEFAULT_OPTIONS.filter, ...profile.options?.filter },
      }
      filterText = formatNameFilter(options.filter)
      const moved =
        (profile.left && !sameLocation(profile.left, left)) || (profile.right && !sameLocation(profile.right, right))
      if (profile.left) left = profile.left
      if (profile.right) right = profile.right
      edited = true
      if (moved) await open()
      else await applyOptions()
    },
    async renameProfile(id: string, name: string) {
      profiles = await renameSyncProfile(id, name.trim())
    },
    async moveProfile(id: string, direction: ProfileMove) {
      profiles = await moveSyncProfile(id, direction)
    },
    async deleteProfile(id: string) {
      profiles = await deleteSyncProfile(id)
      if (loadedProfileId === id) loadedProfileId = null
    },
    dispose() {
      disposed = true
      clearTimeout(filterTimer)
      for (const stop of unlisteners) stop()
      grid.dispose()
      endSession()
    },
  }
}

export type SyncState = ReturnType<typeof createSyncState>
