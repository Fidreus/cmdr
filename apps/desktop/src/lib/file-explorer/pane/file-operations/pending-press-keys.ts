/**
 * What a person presses while a file command of theirs waits before its dialog or start: for the
 * source rows to settle (up to `ROW_SETTLE_BUDGET_MS`), the home-folder guard, a cloud check, the
 * clipboard, or a pre-fill.
 *
 * "F6, Enter" is muscle memory for anyone from Total Commander. Left alone, that Enter
 * reached the pane while the dialog wasn't up yet and OPENED the selected files
 * (ERR-MESYQ), and an Escape stopped nothing. So every such command runs through `run`, and
 * while it waits the explorer's key dispatch offers every key here first (`hold`).
 *
 * - Escape ends the press: nothing opens, nothing starts. It wins over Enter, whichever came
 *   first: the person's last word was "no". A command after it is a new press.
 * - Enter confirms the transfer dialog, and the delete one while it's a trash. Every other
 *   command only keeps it from the pane: nobody confirms a permanent delete, or a name, unseen.
 * - A second command never starts a second press. A copy, move, or compress for a waiting transfer
 *   is held, and its dialog runs it as if pressed there (F5, F6 opens on Move); any other pair
 *   (F5 then F8, F8 twice) drops the second. ❌ Never turn one kind into another. Held as COMMANDS,
 *   off the dispatch core, which already dropped the native menu's echo of the key.
 * - An operation after an Enter is dropped: it would change what the Enter confirmed.
 * - What's typed for New folder and New file is the name (`typedName`), as if typed over the field's
 *   selected pre-fill: Backspace edits it, and what follows an Enter is dropped.
 * - Every other key (arrows, ⌘↩, letters for another command, …) goes on to the pane as before. A
 *   press that isn't a transfer takes Enter and Escape under Shift too, which can still be down from
 *   ⇧F8; that Enter confirms nothing.
 * - An agent's or a guarded command neither holds nor is held.
 */

import type { DialogOperation } from '#lib/file-operations/write-operation-types.js'
import type { Initiator } from '#lib/tauri-commands/index.js'
import { isPrintableKey } from '../type-to-jump/type-to-jump-keys'
import { operationStartIsBlocked } from './operation-start-gate'

/** The dialogs that take more than an Escape from the wait: the transfer dialog, and the ones that ask for a name. */
type OpensDialog = 'transfer' | 'name'

/** What one press held. */
export interface HeldPress {
  key?: 'Enter' | 'Escape'
  /** In the order pressed. Empty under an Escape, and for a press that opens no transfer dialog. */
  operations: DialogOperation[]
  /** Typed for New folder or New file. Empty when Backspace took it all; absent when nothing was typed. */
  typedName?: string
}

/** The typed name as the prop the New folder and New file dialogs open on. */
export function queuedName({ typedName }: HeldPress): { typedName?: string } {
  return typedName === undefined ? {} : { typedName }
}

/** The held Enter as the prop a dialog confirms on (an Escape never reaches one). */
export function queuedEnter(held: HeldPress): { queuedKey?: 'Enter' } {
  return held.key === 'Enter' ? { queuedKey: held.key } : {}
}

/** What the transfer dialog gets: the Enter, and the operation keys in order. */
export function queuedForTransfer(held: HeldPress): { queuedKey?: 'Enter'; queuedOperations?: DialogOperation[] } {
  return { ...queuedEnter(held), ...(held.operations.length > 0 ? { queuedOperations: held.operations } : {}) }
}

/** The command `run` waits with. */
export interface FileCommandPress {
  /** `isPersonAtKeyboard`, or `true` for a command only a person's gesture reaches. */
  byPerson: boolean
  /** The operation this command is in the transfer dialog, if it is one. */
  operation?: DialogOperation
  /** The dialog it opens, when that takes held keys. `operation` implies `'transfer'`; a drop has no operation of its own. */
  opens?: OpensDialog
}

/** A command's own side of its wait. */
export interface WaitingPress {
  /**
   * Ends the wait. Asked once, right before the dialog opens or the operation starts: what the
   * person held for it, or `null` when it mustn't go on, because they pressed Escape or because
   * another dialog came up meanwhile (which a toast says).
   */
  goOn: () => HeldPress | null
  /** Ends the wait too, whatever dialog is open: `true` when an Escape ended it, so nobody needs telling why. */
  isCalledOff: () => boolean
}

export interface PendingPressKeys {
  /**
   * Runs a command that waits, holding what's pressed meanwhile. Answers `start`'s answer, or
   * `false` when the command belonged to a press already waiting. Whatever is still held when
   * `start` ends (a refusal, a guard's alert) is dropped.
   */
  run: (press: FileCommandPress, start: (waiting: WaitingPress) => Promise<boolean>) => Promise<boolean>
  /**
   * Starts holding keys for one press; a newer press takes over from an older one.
   * Returns the press's finish: it stops the holding and answers what was held, once.
   */
  begin: (press: { opens?: OpensDialog }) => () => HeldPress
  /**
   * True when a waiting press took this keydown, so the caller claims it. ❗ Not `take`: the
   * WebKit floor scan matches calls by name, and `take` is `Iterator.prototype.take` (Safari 18.4).
   */
  hold: (e: KeyboardEvent) => boolean
  /** True when a press is waiting, so this command (`null` for one the transfer dialog has no key for) starts nothing itself. */
  holdOperation: (operation: DialogOperation | null) => boolean
}

/** Whether a person at the keyboard pressed this, rather than an agent or a guarded start. */
export function isPersonAtKeyboard(args: { initiator: Initiator; mcpRequestId?: string; guard?: boolean }): boolean {
  return args.initiator === 'user' && args.mcpRequestId === undefined && !args.guard
}

/** An agent's press: nobody types behind it. */
const NOBODY_WAITS: WaitingPress = { goOn: () => ({ operations: [] }), isCalledOff: () => false }

/** Edits the waiting name the way the field would. `false` for a key that types nothing. */
function holdForName(press: HeldPress, e: KeyboardEvent): boolean {
  const erases = e.key === 'Backspace' && !e.metaKey && !e.ctrlKey && !e.altKey
  if (!erases && !isPrintableKey(e)) return false
  if (press.key === undefined) {
    const typed = press.typedName ?? ''
    press.typedName = erases ? typed.slice(0, -1) : typed + e.key
  }
  return true
}

export function createPendingPressKeys(): PendingPressKeys {
  /** The press holding keys right now, or null while none waits. */
  let current: (HeldPress & { opens?: OpensDialog }) | null = null

  function begin({ opens }: { opens?: OpensDialog }): () => HeldPress {
    const press: HeldPress & { opens?: OpensDialog } = { operations: [], opens }
    current = press
    let finished = false
    return () => {
      const answer: HeldPress = {
        ...(press.key ? { key: press.key } : {}),
        ...queuedName(press),
        operations: press.operations,
      }
      if (finished) return { operations: [] }
      finished = true
      if (current !== press) return press.key === 'Escape' ? answer : { operations: [] }
      current = null
      return answer
    }
  }

  function holdOperation(operation: DialogOperation | null): boolean {
    if (current === null || current.key === 'Escape') return false
    if (current.opens === 'transfer' && operation !== null && current.key === undefined) {
      current.operations.push(operation)
    }
    return true
  }

  return {
    begin,
    holdOperation,
    async run({ byPerson, operation, opens = operation && 'transfer' }, start) {
      if (!byPerson) return start(NOBODY_WAITS)
      if (holdOperation(operation ?? null)) return false
      const finish = begin({ opens })
      try {
        return await start({
          goOn: () => {
            const held = finish()
            return held.key === 'Escape' || operationStartIsBlocked() ? null : held
          },
          isCalledOff: () => finish().key === 'Escape',
        })
      } finally {
        finish()
      }
    },
    hold(e) {
      if (current === null) return false
      if (current.opens === 'name' && current.key !== 'Escape' && holdForName(current, e)) return true
      if (e.metaKey || e.ctrlKey || e.altKey) return false
      if (e.shiftKey && current.opens === 'transfer') return false
      if (e.key === 'Escape') {
        current.key = 'Escape'
        current.operations = []
        return true
      }
      if (e.key === 'Enter') {
        if (!e.shiftKey || current.opens === 'name') current.key ??= 'Enter'
        return true
      }
      return false
    },
  }
}
