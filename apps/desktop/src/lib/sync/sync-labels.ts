/**
 * The words and glyphs of Synchronize folders: what a row's arrow shows and says, how a pair
 * compares, and why an action, a guard, or a command didn't go. Every backend answer is typed
 * (`crates/cmdr-sync`: nothing there produces prose), so this is the one place it becomes text.
 */

import { tString } from '#lib/intl/messages.svelte.js'
import { formatInteger } from '#lib/intl/number-format.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'
import type { IconName } from '#lib/ui/icons/icon-map.js'
import type {
  ActionRefusal,
  GuardRefusal,
  PlanAction,
  SyncError,
  SyncRow,
  SyncWarning,
  Verdict,
} from '#lib/tauri-commands/sync.js'

/** How the arrow column draws a row's action: a glyph, its tone, and which edge it leans to. */
export interface ActionGlyph {
  icon: IconName
  /** `copy` accent, `delete` danger, `attention` warning, `quiet` tertiary. Never the only cue. */
  tone: 'copy' | 'delete' | 'attention' | 'quiet'
  /** A delete leans to the side it deletes on, so `×` reads as "this side goes". */
  lean: 'left' | 'right' | 'center'
}

/** The glyph for a row: → ← for copies, × for deletes, = for equal, · for nothing or skip, ? undecided. */
export function actionGlyph(row: Pick<SyncRow, 'action' | 'verdict'>): ActionGlyph {
  switch (row.action) {
    case 'copyToRight':
      return { icon: 'arrow-right', tone: 'copy', lean: 'center' }
    case 'copyToLeft':
      return { icon: 'arrow-left', tone: 'copy', lean: 'center' }
    case 'deleteLeft':
      return { icon: 'x', tone: 'delete', lean: 'left' }
    case 'deleteRight':
      return { icon: 'x', tone: 'delete', lean: 'right' }
    case 'undecided':
      return { icon: 'circle-question-mark', tone: 'attention', lean: 'center' }
    case 'skip':
      return { icon: 'dot', tone: 'quiet', lean: 'center' }
    case 'nothing':
      return { icon: row.verdict === 'equal' ? 'equal' : 'dot', tone: 'quiet', lean: 'center' }
  }
}

const ACTION_KEYS: Readonly<Record<PlanAction, MessageKey>> = {
  nothing: 'sync.action.nothing',
  copyToRight: 'sync.action.copyToRight',
  copyToLeft: 'sync.action.copyToLeft',
  deleteLeft: 'sync.action.deleteLeft',
  deleteRight: 'sync.action.deleteRight',
  skip: 'sync.action.skip',
  undecided: 'sync.action.undecided',
}

export function actionWords(action: PlanAction): string {
  return tString(ACTION_KEYS[action])
}

const VERDICT_KEYS: Readonly<Record<Verdict, MessageKey>> = {
  leftOnly: 'sync.verdict.leftOnly',
  rightOnly: 'sync.verdict.rightOnly',
  equal: 'sync.verdict.equal',
  leftNewer: 'sync.verdict.leftNewer',
  rightNewer: 'sync.verdict.rightNewer',
  differs: 'sync.verdict.differs',
  typeConflict: 'sync.verdict.typeConflict',
  unknown: 'sync.verdict.unknown',
  contentPending: 'sync.verdict.contentPending',
}

export function verdictWords(verdict: Verdict): string {
  return tString(VERDICT_KEYS[verdict])
}

/** Which side a verdict favors, for the name tint: the newer copy, or the only one. */
export function winningSide(verdict: Verdict): 'left' | 'right' | null {
  if (verdict === 'leftOnly' || verdict === 'leftNewer') return 'left'
  if (verdict === 'rightOnly' || verdict === 'rightNewer') return 'right'
  return null
}

/** A verdict the person should look at: a type conflict, or one the comparison couldn't see into. */
export function isTroubleVerdict(verdict: Verdict): boolean {
  return verdict === 'typeConflict' || verdict === 'unknown'
}

/** Why `sync_set_action` kept a row as it was. */
export function refusalText(refusal: ActionRefusal): string {
  switch (refusal.type) {
    case 'compareOnly':
      return tString('sync.refusal.compareOnly')
    case 'sideNotWritten':
      return tString('sync.refusal.sideNotWritten', { side: refusal.side })
    case 'modeNeverDeletes':
      return tString('sync.refusal.modeNeverDeletes')
    case 'noEntry':
      return tString('sync.refusal.noEntry', { side: refusal.side })
    case 'unknownEntry':
      return tString('sync.refusal.unknownEntry')
    case 'notAChoice':
      return tString('sync.refusal.notAChoice')
  }
}

/** A command's typed answer as the line above the list (or in place of it, for a side that can't open). */
export function problemText(error: SyncError): string {
  if (isSideProblem(error)) return sideProblemText(error)
  switch (error.type) {
    case 'sessionNotFound':
    case 'notReady':
    case 'unknownItem':
      return tString('sync.problem.ended')
    case 'busy':
      return tString('sync.problem.busy')
    case 'cancelled':
      return tString('sync.problem.cancelled')
    case 'actionRefused':
      return refusalText(error.refusal)
    case 'setAsideFolder':
      return tString('sync.problem.setAsideFolder')
    case 'staleRows':
      return tString('sync.problem.staleRows')
    case 'rootsOverlap':
      return tString('sync.problem.rootsOverlap')
    case 'reviewChanged':
      return tString('sync.problem.reviewChanged')
    case 'guardRefused':
      return error.refusals.length > 0 ? guardText(error.refusals[0]) : tString('sync.problem.couldntStart')
    case 'nothingToDo':
      return tString('sync.problem.nothingToDo')
    case 'couldntStart':
      return tString('sync.problem.couldntStart')
    case 'internal':
      return tString('sync.problem.internal')
  }
}

type SideProblem = Extract<SyncError, { type: 'volumeNotFound' | 'rootUnreadable' | 'invalidPath' | 'tooLarge' }>

const SIDE_PROBLEM_KEYS: Readonly<Record<SideProblem['type'], MessageKey>> = {
  volumeNotFound: 'sync.problem.volumeNotFound',
  rootUnreadable: 'sync.problem.rootUnreadable',
  invalidPath: 'sync.problem.invalidPath',
  tooLarge: 'sync.problem.tooLarge',
}

function sideProblemText(error: SideProblem): string {
  return tString(SIDE_PROBLEM_KEYS[error.type], { side: error.side })
}

/** Whether an open answer means a side can't be compared at all (the list's place shows it). */
export function isSideProblem(error: SyncError): error is SideProblem {
  return error.type in SIDE_PROBLEM_KEYS
}

/** What stops a run, on the review step. */
export function guardText(refusal: GuardRefusal): string {
  switch (refusal.type) {
    case 'tooManyRemovals':
      return tString('sync.guard.tooManyRemovals', {
        side: refusal.side,
        removingText: formatInteger(refusal.removing),
        totalText: formatInteger(refusal.total),
        limitText: formatInteger(refusal.limitPercent),
      })
    case 'emptySideWouldMirror':
      return tString('sync.guard.emptySideWouldMirror', { side: refusal.side })
    case 'readOnlyTarget':
      return tString('sync.guard.readOnlyTarget', { side: refusal.side })
    case 'rootInsideRoute':
      return tString('sync.guard.rootInsideRoute', { side: refusal.side, route: refusal.route })
    case 'rootsOverlap':
      return tString('sync.guard.rootsOverlap')
    case 'actionOutsideMode':
      return tString('sync.guard.actionOutsideMode', {
        count: refusal.count,
        countText: formatInteger(refusal.count),
      })
  }
}

/**
 * A caution the review shows that its groups don't already say, or `null`. Older-overwrites-newer
 * and permanent deletes ARE groups there (with their notes), so they don't repeat as warnings.
 */
export function warningText(warning: SyncWarning): string | null {
  switch (warning.type) {
    case 's3DatesAreUploadTimes':
      return tString('sync.warning.s3DatesAreUploadTimes', { side: warning.side })
    case 'unreadableFolders':
      return tString('sync.warning.unreadableFolders', {
        count: warning.count,
        countText: formatInteger(warning.count),
      })
    case 'olderOverwritesNewer':
    case 'permanentDeletes':
      return null
  }
}
