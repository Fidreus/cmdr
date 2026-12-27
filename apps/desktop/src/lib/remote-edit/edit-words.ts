/**
 * What a file being edited says and offers: its typed state turned into words, a tone, and the
 * actions its row shows. Pure and exhaustive over the wire's enums, so a new variant is a compile
 * error here. ❌ No sentence about an edit is written anywhere else.
 */

import type {
  PutBackRefusal,
  RemoteEdit,
  RemoteEditNotOpened,
  RemoteEditNotice,
  RemoteEditOpenEnded,
  RemoteEditPlace,
  RemoteEditRefusal,
  RemoteEditStatus,
} from '#lib/ipc/bindings.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { joinSentences } from '#lib/intl/sentence-join.js'
import { formatInteger } from '#lib/intl/number-format.js'
import { formatByteSize } from '#lib/units/index.js'
import { formatTimeOfDay } from '#lib/settings/format-utils.js'
import { formatDateTime } from '#lib/settings/reactive-settings.svelte.js'
import { parentOrRoot, schemeUrlRoot } from '#lib/path/grammar.js'
import { displayPath } from '#lib/utils/display-path.js'
import { shortcutAsText } from '#lib/shortcuts/reactive-shortcuts.svelte.js'
import { placeKey } from './place-words'

/** `ok` when the server has everything, `attention` when the person may have to do something. */
export type EditTone = 'plain' | 'ok' | 'attention'

export interface EditStateWords {
  tone: EditTone
  text: string
  /** The bar under it: 0–1, `null` while nobody knows how much there is, absent when nothing moves. */
  progress?: number | null
}

/** The server's name for a sentence with a `{hasServer, select, …}` arm. */
export function serverParams(serverName: string | null): { hasServer: 'yes' | 'no'; server: string } {
  return { hasServer: serverName === null ? 'no' : 'yes', server: serverName ?? '' }
}

/** `done` of `total` in words, or the plain verb while the total is unknown. */
function amount(
  { done, total }: { done: number; total: number | null },
  keys: { plain: MessageKey; amount: MessageKey },
): EditStateWords {
  if (total === null || total === 0) return { tone: 'plain', text: tString(keys.plain), progress: null }
  return {
    tone: 'plain',
    text: tString(keys.amount, { doneText: formatByteSize(done), totalText: formatByteSize(total) }),
    progress: Math.min(1, done / total),
  }
}

/** A time for today, else the whole date: a session can stay open for days. */
function whenWords(atMs: number, nowMs: number): string {
  const seconds = Math.floor(atMs / 1000)
  const sameDay = new Date(atMs).toDateString() === new Date(nowMs).toDateString()
  return sameDay ? formatTimeOfDay(seconds) : formatDateTime(seconds)
}

const REFUSAL_KEYS: Record<RemoteEditRefusal, MessageKey> = {
  noPermission: 'remoteEdit.refused.noPermission',
  noRoom: 'remoteEdit.refused.noRoom',
  gone: 'remoteEdit.refused.gone',
  accessWouldChange: 'remoteEdit.refused.accessWouldChange',
  // Only a file inside a zip meets these two.
  zipGone: 'remoteEdit.zip.refused.zipGone',
  zipCantChange: 'remoteEdit.zip.refused.zipCantChange',
  other: 'remoteEdit.refused.other',
  copyMissing: 'remoteEdit.refused.copyMissing',
  copyUnreadable: 'remoteEdit.refused.copyUnreadable',
  noLocalRoom: 'remoteEdit.refused.noLocalRoom',
  trash: 'remoteEdit.refused.trash',
}

/** Whether “Your edit is safe” is true and news: not about a copy that's gone or can't be read. */
function promisesSafety(why: RemoteEditRefusal): boolean {
  return why !== 'copyMissing' && why !== 'copyUnreadable' && why !== 'trash'
}

/** A refusal's sentence, with the one that says the edit is safe where that holds. */
export function refusalWords(
  why: RemoteEditRefusal,
  { hasUnsent, place }: Pick<RemoteEdit, 'hasUnsent' | 'place'>,
): string {
  const reason = tString(placeKey(REFUSAL_KEYS[why], place))
  return hasUnsent && promisesSafety(why) ? joinSentences([reason, tString('remoteEdit.state.editSafe')]) : reason
}

export interface StateContext {
  /** The server's name, remembered from before it went away (`RemoteEdit.serverName` is `null` then). */
  serverName: string | null
  nowMs: number
}

function unsentWords({ saves, reason }: Extract<RemoteEditStatus, { type: 'unsent' }>, place: RemoteEditPlace): string {
  switch (reason) {
    case 'manual':
      return tString(placeKey('remoteEdit.state.unsentManual', place), {
        count: saves,
        countText: formatInteger(saves),
      })
    case 'keptFromLastRun':
      return tString(placeKey('remoteEdit.state.unsentLastRun', place))
    case 'keptForLater':
      return tString(placeKey('remoteEdit.state.unsentForLater', place))
    case 'emptied':
      return tString(placeKey('remoteEdit.state.unsentEmptied', place))
  }
}

/** One file's state in plain words. */
export function editStateWords(edit: RemoteEdit, { serverName, nowMs }: StateContext): EditStateWords {
  const { status, place } = edit
  const say = (key: MessageKey, params?: Parameters<typeof tString>[1]): string => tString(placeKey(key, place), params)
  const keys = (plain: MessageKey, withAmount: MessageKey): { plain: MessageKey; amount: MessageKey } => ({
    plain: placeKey(plain, place),
    amount: placeKey(withAmount, place),
  })
  const attention = (text: string): EditStateWords => ({ tone: 'attention', text })
  const andSafe = (text: string): string =>
    edit.hasUnsent ? joinSentences([text, tString('remoteEdit.state.editSafe')]) : text
  switch (status.type) {
    case 'opening':
      return amount(status, keys('remoteEdit.state.downloading', 'remoteEdit.state.downloadingAmount'))
    case 'clean':
      return { tone: 'plain', text: tString('remoteEdit.state.clean') }
    case 'settling':
      return { tone: 'plain', text: say('remoteEdit.state.settling') }
    case 'uploading':
      return amount(status, keys('remoteEdit.state.uploading', 'remoteEdit.state.uploadingAmount'))
    case 'saved':
      return { tone: 'ok', text: say('remoteEdit.state.saved', { time: whenWords(status.at, nowMs) }) }
    case 'unsent':
      return attention(unsentWords(status, place))
    case 'waiting':
      return attention(andSafe(say('remoteEdit.state.waiting', serverParams(serverName))))
    case 'unrecognized':
      return attention(andSafe(say('remoteEdit.state.unrecognized', serverParams(serverName))))
    case 'conflict':
      return attention(
        status.about === 'putBack'
          ? say('remoteEdit.state.conflictPutBack')
          : andSafe(say('remoteEdit.state.conflict')),
      )
    case 'refused':
      return attention(refusalWords(status.why, edit))
    case 'reloading':
      return { tone: 'plain', text: tString('remoteEdit.state.reloading') }
    case 'ending':
      return { tone: 'plain', text: tString('remoteEdit.state.ending') }
  }
}

/** Who can open the file, and its tags, may have changed with a save, and nobody can tell. */
export function unsureWords(place: RemoteEditPlace): string {
  return tString(placeKey('remoteEdit.row.attributesUnsure', place))
}

/** The file's folder as the server spells it: no scheme, account, or port, since the server's name sits beside it. */
export function folderWords(path: string): string {
  const root = schemeUrlRoot(path)
  const folder = parentOrRoot(path)
  return displayPath(root === null ? folder : `/${folder.slice(root.length)}`)
}

/** What a row's button does. `resolve`, `putBack`, and `stop` ask first where there's something to ask. */
export type EditAction =
  | 'resolve'
  | 'uploadNow'
  | 'acceptPlace'
  | 'tryAgain'
  | 'saveAsNew'
  | 'putBack'
  | 'show'
  | 'stop'
  | 'cancelOpening'

export const ACTION_KEYS: Record<EditAction, MessageKey> = {
  resolve: 'remoteEdit.action.resolve',
  uploadNow: 'remoteEdit.action.uploadNow',
  acceptPlace: 'remoteEdit.action.acceptPlace',
  tryAgain: 'remoteEdit.action.tryAgain',
  saveAsNew: 'remoteEdit.action.saveAsNew',
  putBack: 'remoteEdit.action.putBack',
  show: 'remoteEdit.action.show',
  stop: 'remoteEdit.action.stop',
  cancelOpening: 'remoteEdit.action.cancelOpening',
}

/**
 * The actions that move a file on, which a row draws as its primary button. ❌ Not `acceptPlace`: whether
 * that's their server is the person's to know, and nothing here should lean them to a yes.
 */
export function isMainAction(action: EditAction): boolean {
  return action === 'resolve' || action === 'uploadNow' || action === 'tryAgain' || action === 'saveAsNew'
}

function refusedActions(why: RemoteEditRefusal, place: RemoteEditPlace): EditAction[] {
  switch (why) {
    case 'gone':
      return ['saveAsNew']
    // Somebody may change the access to one Cmdr can give, so trying again can help too. A new file
    // inside the same zip would change the zip's access all the same.
    case 'accessWouldChange':
      return place === 'zip' ? ['tryAgain'] : ['saveAsNew', 'tryAgain']
    // Nothing is left to upload.
    case 'copyMissing':
      return []
    case 'noPermission':
    case 'noRoom':
    case 'zipGone':
    case 'zipCantChange':
    case 'other':
    case 'copyUnreadable':
    case 'noLocalRoom':
    case 'trash':
      return ['tryAgain']
  }
}

/** The actions a file's row offers now, main one first. `putBack` where there's something to undo. */
export function editActions(edit: RemoteEdit): EditAction[] {
  const rest: EditAction[] = [...(edit.canPutBack ? (['putBack'] as const) : []), 'show', 'stop']
  const { status } = edit
  switch (status.type) {
    case 'opening':
      return ['cancelOpening']
    case 'clean':
    case 'settling':
    case 'saved':
      return rest
    // A put-back meets the running upload, so it waits for it.
    case 'uploading':
      return ['show', 'stop']
    // Waiting goes on by itself, but asks only now and then.
    case 'unsent':
    case 'waiting':
      return ['uploadNow', ...rest]
    case 'unrecognized':
      return ['acceptPlace', ...rest]
    case 'conflict':
      return ['resolve', 'show', 'stop']
    case 'refused':
      return [...refusedActions(status.why, edit.place), ...rest]
    case 'reloading':
    case 'ending':
      return ['show']
  }
}

/** What the corner item says. */
export type EditChip = {
  kind: 'editing' | 'uploading' | 'unsent' | 'waiting' | 'conflict'
  /** Draws in the warning color: the person may have to do something. */
  attention: boolean
}

function chipKind({ status }: RemoteEdit): EditChip['kind'] {
  switch (status.type) {
    case 'conflict':
      return 'conflict'
    case 'refused':
    case 'unsent':
    case 'unrecognized': // only a person can say more about it
      return 'unsent'
    case 'waiting':
      return 'waiting'
    case 'uploading':
      return 'uploading'
    case 'opening':
    case 'clean':
    case 'settling':
    case 'saved':
    case 'reloading':
    case 'ending':
      return 'editing'
  }
}

/** Most urgent first: what needs an answer, what needs a look, what goes on by itself. */
const URGENCY: EditChip['kind'][] = ['conflict', 'unsent', 'waiting', 'uploading', 'editing']

/** What the corner says about every listed file, or `null` when none is listed. The most urgent one wins. */
export function editChip(listed: readonly RemoteEdit[]): EditChip | null {
  const kinds = listed.map(chipKind)
  const kind = URGENCY.find((candidate) => kinds.includes(candidate))
  if (kind === undefined) return null
  return { kind, attention: kind !== 'editing' && kind !== 'uploading' }
}

/** The file the corner's words are about, `null` where they're about all of them. */
export function chipSpeaksOf(listed: readonly RemoteEdit[]): string | null {
  const chip = editChip(listed)
  if (chip === null || chip.kind === 'editing') return null
  return troubleFirst(listed).find((edit) => chipKind(edit) === chip.kind)?.sessionId ?? null
}

/** Where a file stands in the list: what needs the person, then what waits, then the rest. */
function listRank({ status }: RemoteEdit): number {
  switch (status.type) {
    case 'conflict':
      return 0
    case 'refused':
      return 1
    case 'unrecognized':
      return 2
    case 'waiting':
      return 3
    case 'unsent':
      return 4
    case 'opening':
    case 'clean':
    case 'settling':
    case 'uploading':
    case 'saved':
    case 'reloading':
    case 'ending':
      return 5
  }
}

/** The list's order as it opens. Files of one kind stay in the order they were opened. */
export function troubleFirst(listed: readonly RemoteEdit[]): RemoteEdit[] {
  return [...listed].sort((a, b) => listRank(a) - listRank(b))
}

const CHIP_KEYS: Record<EditChip['kind'], MessageKey> = {
  editing: 'remoteEdit.chip.editing',
  uploading: 'remoteEdit.chip.uploading',
  unsent: 'remoteEdit.chip.unsent',
  waiting: 'remoteEdit.chip.waiting',
  conflict: 'remoteEdit.chip.conflict',
}

/** It can speak of files in several places at once, so its sentences name none. */
export function chipWords(kind: EditChip['kind'], count: number): string {
  return tString(CHIP_KEYS[kind], { count, countText: formatInteger(count) })
}

const PUT_BACK_REFUSAL_KEYS: Record<PutBackRefusal['type'], MessageKey> = {
  noSuchEdit: 'remoteEdit.putBackRefused.noSuchEdit',
  alreadyUndone: 'remoteEdit.putBackRefused.alreadyUndone',
  originalGone: 'remoteEdit.putBackRefused.originalGone',
  fileGone: 'remoteEdit.putBackRefused.fileGone',
  serverAway: 'remoteEdit.putBackRefused.serverAway',
  refused: 'remoteEdit.putBackRefused.refused',
  checkOver: 'remoteEdit.putBackRefused.checkOver',
}

export function putBackRefusalWords(why: PutBackRefusal): string {
  return tString(PUT_BACK_REFUSAL_KEYS[why.type])
}

/** Whether those words name something to do besides asking again, so the toast stays for longer. */
export function putBackRefusalNamesNextStep(why: PutBackRefusal): boolean {
  return why.type === 'serverAway'
}

/** Whether asking once more can end differently. */
export function putBackMayWorkLater(why: PutBackRefusal): boolean {
  return why.type === 'serverAway' || why.type === 'refused' || why.type === 'checkOver'
}

/** Why a file didn't open, for the reasons that are this feature's own; an app's refusal has its own toasts. */
export type OwnNotOpened = Exclude<RemoteEditNotOpened, { type: 'editor' } | { type: 'app' }>

export function notOpenedWords(
  why: OwnNotOpened,
  { fileName, place }: Pick<RemoteEditOpenEnded, 'fileName' | 'place'>,
): string {
  const say = (key: MessageKey): string => tString(placeKey(key, place), { fileName })
  switch (why.type) {
    case 'tooLarge':
      return tString(placeKey('remoteEdit.notOpened.tooLarge', place), {
        fileName,
        size: formatByteSize(why.size),
        limit: formatByteSize(why.limit),
      })
    case 'noLocalRoom':
      return say('remoteEdit.notOpened.noLocalRoom')
    case 'gone':
      return say('remoteEdit.notOpened.gone')
    case 'notAFile':
      return say('remoteEdit.notOpened.notAFile')
    case 'passwordProtected': {
      const viewKey = shortcutAsText('file.view', 'toast')
      return tString('remoteEdit.zip.notOpened.passwordProtected', {
        fileName,
        hasViewKey: viewKey === undefined ? 'no' : 'yes',
        viewKey: viewKey ?? '',
      })
    }
    case 'noPermission':
      return say('remoteEdit.notOpened.noPermission')
    case 'serverAway':
      return say('remoteEdit.notOpened.serverAway')
    case 'unreadable':
      return say('remoteEdit.notOpened.unreadable')
    case 'runsWhenOpened':
      return say('remoteEdit.notOpened.runsWhenOpened')
  }
}

/** Whether those words name something to do besides opening the file again, so the toast stays for longer. */
export function notOpenedNamesNextStep(why: OwnNotOpened): boolean {
  switch (why.type) {
    case 'tooLarge':
    case 'noLocalRoom':
    case 'runsWhenOpened':
      return true
    // Nothing to do, a wait, or the key that does work (`ui/DETAILS.md` § Toast system).
    case 'gone':
    case 'notAFile':
    case 'passwordProtected':
    case 'noPermission':
    case 'serverAway':
    case 'unreadable':
      return false
  }
}

/** A notice as a system notification. */
export function notificationWords({ fileName, place, notice }: Omit<RemoteEditNotice, 'sessionId'>): {
  title: string
  body: string
} {
  switch (notice.type) {
    case 'switchedToManual':
      return {
        title: tString(placeKey('remoteEdit.notify.manualTitle', place), { fileName }),
        body: tString(placeKey('remoteEdit.notify.manualBody', place)),
      }
    case 'conflict':
      return {
        title: tString(placeKey('remoteEdit.conflict.title', place), { fileName }),
        body: tString('remoteEdit.notify.conflictBody'),
      }
    case 'unrecognized':
      return {
        title: tString('remoteEdit.notify.unrecognizedTitle', { fileName }),
        body: tString(placeKey('remoteEdit.notify.unrecognizedBody', place)),
      }
    case 'emptied':
      return {
        title: tString('remoteEdit.notify.emptiedTitle', { fileName }),
        body: tString(placeKey('remoteEdit.notify.emptiedBody', place)),
      }
    case 'refused':
      return {
        title: tString('remoteEdit.notify.refusedTitle', { fileName }),
        // The notice carries no `hasUnsent`; a refusal is about an edit, and the reasons that can't
        // promise its safety leave the promise out themselves.
        body: refusalWords(notice.why, { hasUnsent: true, place }),
      }
  }
}
