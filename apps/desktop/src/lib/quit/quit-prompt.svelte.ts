/**
 * The main window's view of a held quit.
 *
 * The backend owns the decision and the deadline (`src-tauri/src/quit/`). This
 * module only mirrors it: it opens the dialog on `quit-requested`, counts the
 * seconds down for display, sends whichever answer the user picks, and closes
 * on `quit-called-off` when the answer came from somewhere else (an agent over
 * MCP), where nothing would otherwise take the prompt down.
 *
 * **The countdown here is decoration.** It's derived from a wall-clock target
 * rather than decremented per tick, so a throttled or busy webview shows the
 * honest number instead of drifting behind — and if this module never runs at
 * all, Rust's timer still fires. See `CLAUDE.md`.
 */

import type { UnlistenFn } from '@tauri-apps/api/event'
import {
  onQuitCalledOff,
  onQuitRequested,
  onQuitWaitsForUploads,
  quitAfterUploading,
  quitCancel,
  quitConfirm,
  type OperationSnapshot,
  type UnsentEdit,
} from '#lib/tauri-commands/index.js'
import { getAppLogger } from '#lib/logging/logger.js'

const log = getAppLogger('quit')

/** How often the displayed number is recomputed. Four times a second so the
 *  visible digit changes within a frame or two of the real second boundary,
 *  without a per-frame loop. */
const TICK_MS = 250

/** The entries of a list from the event that can be shown. ❗ A list that's missing or broken is an
 *  empty one: the prompt then says less, where a throw would leave a held quit with no question. */
function usable<T extends object>(name: string, list: T[]): T[] {
  const received: unknown = list
  const entries = Array.isArray(received)
    ? received.filter((entry): entry is T => typeof entry === 'object' && entry !== null)
    : []
  if (!Array.isArray(received) || entries.length < received.length) {
    log.error('The held quit came with an unusable {name}; asking without it', { name })
  }
  return entries
}

class QuitPrompt {
  /** The operations the backend is holding the quit for. Empty means closed. */
  operations = $state<OperationSnapshot[]>([])
  /** Edited server files whose newest saves the server doesn't have. Quitting keeps them. */
  unsentEdits = $state<UnsentEdit[]>([])
  /** "Upload and quit" was chosen: the clock is now how long the uploads may take. */
  uploading = $state(false)
  open = $state(false)
  /** Seconds left, floored, never below zero. Display only. */
  secondsLeft = $state(0)

  /** Wall-clock moment the backend's deadline expires. */
  #deadlineAt = 0
  #ticker: ReturnType<typeof setInterval> | null = null

  /** Opens the prompt for a fresh `quit-requested`. */
  show({
    operations,
    unsentEdits,
    countdownMs,
  }: {
    operations: OperationSnapshot[]
    unsentEdits: UnsentEdit[]
    countdownMs: number
  }) {
    this.operations = usable('operations', operations)
    this.unsentEdits = usable('unsentEdits', unsentEdits)
    this.uploading = false
    this.open = true
    this.#startClock(countdownMs)
  }

  /** The uploads "Upload and quit" asked for are running. */
  waitForUploads(countdownMs: number) {
    if (!this.open) return
    this.uploading = true
    this.#startClock(countdownMs)
  }

  #startClock(countdownMs: number) {
    this.#deadlineAt = Date.now() + countdownMs
    this.#retick()
    this.#ticker ??= setInterval(() => {
      this.#retick()
    }, TICK_MS)
  }

  /** The user is going ahead. The dialog stays up (with the buttons gone
   *  nowhere useful) because the app is about to disappear anyway; leaving it
   *  visible avoids a flash of the file panes on the way out. */
  confirm() {
    void quitConfirm().catch((e: unknown) => {
      // The gate's deadline is the backstop, so a dropped confirm costs
      // the user a wait, not the quit.
      log.warn('Confirming the quit returned an error: {error}', { error: e })
    })
  }

  /** Upload the unsent edits, then quit. The prompt stays up and shows how long that may take. */
  uploadAndQuit() {
    void quitAfterUploading().catch((e: unknown) => {
      // The first deadline still runs, and it keeps the edits for later.
      log.warn('Uploading before the quit returned an error: {error}', { error: e })
    })
  }

  /** The user is staying. Closes the prompt and drops the countdown. */
  keepWorking() {
    this.#close()
    void quitCancel().catch((e: unknown) => {
      log.warn('Calling off the quit returned an error: {error}', { error: e })
    })
  }

  /** The quit was called off from somewhere that isn't this dialog (an agent
   *  over MCP). The gate is already released; this only takes the prompt down,
   *  so nothing is left counting toward a quit that will never come. */
  dismiss() {
    this.#close()
  }

  #retick() {
    this.secondsLeft = Math.max(0, Math.ceil((this.#deadlineAt - Date.now()) / 1000))
  }

  #close() {
    this.open = false
    this.operations = []
    this.unsentEdits = []
    this.uploading = false
    if (this.#ticker !== null) {
      clearInterval(this.#ticker)
      this.#ticker = null
    }
  }
}

export const quitPrompt = new QuitPrompt()

let unlistenRequested: Promise<UnlistenFn> | undefined
let unlistenUploads: Promise<UnlistenFn> | undefined
let unlistenCalledOff: Promise<UnlistenFn> | undefined

/** Starts listening for the backend holding a quit, and for one being called
 *  off. Main window only: it's the window that owns the app's dialogs. */
export function initQuitPrompt() {
  unlistenRequested ??= onQuitRequested((event) => {
    quitPrompt.show(event)
  })
  unlistenUploads ??= onQuitWaitsForUploads(({ countdownMs }) => {
    quitPrompt.waitForUploads(countdownMs)
  })
  unlistenCalledOff ??= onQuitCalledOff(() => {
    quitPrompt.dismiss()
  })
}

export function cleanupQuitPrompt() {
  for (const pending of [unlistenRequested, unlistenUploads, unlistenCalledOff]) {
    void pending?.then((stop) => {
      stop()
    })
  }
  unlistenRequested = undefined
  unlistenUploads = undefined
  unlistenCalledOff = undefined
}
