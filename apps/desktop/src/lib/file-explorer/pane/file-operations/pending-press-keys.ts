/**
 * What a person presses while their F5/F6 waits for the source rows to settle
 * (`transfer-dialog-opener.ts`, up to `ROW_SETTLE_BUDGET_MS`): Enter, Escape, and the copy,
 * move, and compress commands.
 *
 * "F6, Enter" is muscle memory for anyone from Total Commander. Left alone, that Enter
 * reached the pane while the dialog wasn't up yet and OPENED the selected files
 * (ERR-MESYQ). So while a press waits, the explorer's key dispatch hands Enter and
 * Escape here instead: a held Enter confirms the transfer dialog once it opens, and a held
 * Escape ends the press, so nothing opens or starts.
 *
 * - A copy, move, or compress command during the wait never starts a second press: it's held, and
 *   the dialog runs it as if pressed there (F5, F6 opens on Move). Held as a COMMAND, off the
 *   dispatch core, which already dropped the native menu's echo of the key.
 * - At most ONE of Enter and Escape is held: a second Enter changes nothing, and neither does an
 *   operation after it, which would change what the Enter confirmed.
 * - Escape wins over Enter, whichever came first: the person's last word was "no". An operation
 *   after it is a new press, and the one it ended still answers with its Escape.
 * - Of the keys, only a bare Enter or Escape is taken. Everything else (arrows, ⌘↩, …) goes on to the
 *   pane as before.
 * - A press that ends without a dialog (refused, or a guard's alert) drops the key.
 */

import type { DialogOperation } from '#lib/file-operations/write-operation-types.js'

/** What one press held. */
export interface HeldPress {
  key?: 'Enter' | 'Escape'
  /** In the order pressed. Empty under an Escape. */
  operations: DialogOperation[]
}

export interface PendingPressKeys {
  /**
   * Starts holding keys for one press; a newer press takes over from an older one.
   * Returns the press's finish: it stops the holding and answers what was held, once.
   */
  begin: () => () => HeldPress
  /**
   * True when a waiting press took this keydown, so the caller claims it. ❗ Not `take`: the
   * WebKit floor scan matches calls by name, and `take` is `Iterator.prototype.take` (Safari 18.4).
   */
  hold: (e: KeyboardEvent) => boolean
  /** True when a press is waiting, so this command belongs to its dialog and starts nothing itself. */
  holdOperation: (operation: DialogOperation) => boolean
}

function hasModifier(e: KeyboardEvent): boolean {
  return e.metaKey || e.ctrlKey || e.altKey || e.shiftKey
}

export function createPendingPressKeys(): PendingPressKeys {
  /** The press holding keys right now, or null while none waits. */
  let current: HeldPress | null = null

  return {
    begin() {
      const press: HeldPress = { operations: [] }
      current = press
      let finished = false
      return () => {
        if (finished) return { operations: [] }
        finished = true
        if (current !== press) return press.key === 'Escape' ? press : { operations: [] }
        current = null
        return press
      }
    },
    hold(e) {
      if (current === null || hasModifier(e)) return false
      if (e.key === 'Escape') {
        current.key = 'Escape'
        current.operations = []
        return true
      }
      if (e.key === 'Enter') {
        current.key ??= 'Enter'
        return true
      }
      return false
    },
    holdOperation(operation) {
      if (current === null || current.key === 'Escape') return false
      if (current.key === undefined) current.operations.push(operation)
      return true
    },
  }
}
