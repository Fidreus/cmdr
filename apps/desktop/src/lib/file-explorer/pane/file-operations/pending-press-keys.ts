/**
 * The Enter or Escape a person presses while their F5/F6 waits for the source rows to
 * settle (`transfer-dialog-opener.ts`, up to `ROW_SETTLE_BUDGET_MS`).
 *
 * "F6, Enter" is muscle memory for anyone from Total Commander. Left alone, that Enter
 * reached the pane while the dialog wasn't up yet and OPENED the selected files
 * (ERR-MESYQ). So while a press waits, the explorer's key dispatch hands Enter and
 * Escape here instead, and the transfer dialog gets the held key once it opens:
 * Enter confirms, Escape closes it.
 *
 * - At most ONE key is held: a second Enter changes nothing.
 * - Escape wins over Enter, whichever came first: the person's last word was "no".
 * - Only a bare Enter or Escape is taken. Everything else (arrows, ⌘↩, …) goes on to the
 *   pane as before.
 * - A press that ends without a dialog (refused, or a guard's alert) drops the key.
 */

export type QueuedPressKey = 'Enter' | 'Escape'

export interface PendingPressKeys {
  /**
   * Starts holding keys for one press; a newer press takes over from an older one.
   * Returns the press's finish: it stops the holding and answers the held key, once.
   */
  begin: () => () => QueuedPressKey | undefined
  /**
   * True when a waiting press took this keydown, so the caller claims it. ❗ Not `take`: the
   * WebKit floor scan matches calls by name, and `take` is `Iterator.prototype.take` (Safari 18.4).
   */
  hold: (e: KeyboardEvent) => boolean
}

function hasModifier(e: KeyboardEvent): boolean {
  return e.metaKey || e.ctrlKey || e.altKey || e.shiftKey
}

export function createPendingPressKeys(): PendingPressKeys {
  /** The press holding keys right now, or null while none waits. */
  let current: { held: QueuedPressKey | undefined } | null = null

  return {
    begin() {
      const press: { held: QueuedPressKey | undefined } = { held: undefined }
      current = press
      let finished = false
      return () => {
        if (finished) return undefined
        finished = true
        if (current !== press) return undefined
        current = null
        return press.held
      }
    },
    hold(e) {
      if (current === null || hasModifier(e)) return false
      if (e.key === 'Escape') {
        current.held = 'Escape'
        return true
      }
      if (e.key === 'Enter') {
        current.held ??= 'Enter'
        return true
      }
      return false
    },
  }
}
