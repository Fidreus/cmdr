/**
 * The viewer window's unlock prompt: opening a file inside a password-locked container
 * (an encrypted zip or 7z entry) answered `needsPassword`, so the window asks for the
 * password, hands it to the container, and retries the open.
 *
 * The password goes through `unlock_container`, the same seam the main window's prompt
 * uses, so it lands on the container's volume: the panes, a later copy, and "Open with"
 * all get it too, until the archive leaves the volume cache. An archive stores it
 * unchecked and the retried open proves it, so a wrong one comes back as a fresh
 * `needsPassword` with `wrongAttempt`, and the page raises the prompt again in its
 * retry state. A repo checks it first, with the prompt still up.
 *
 * Cancel only closes the prompt. ❌ It never forgets the container's password: the
 * viewer stored nothing new, and wiping one the panes stored would lock them again.
 * The page's inline message stays behind with Retry, which re-runs the open (and so
 * prompts again).
 *
 * Unlike the main window's prompt, this one isn't mirrored into the MCP state: that
 * mirror describes the main window's prompt, which an agent may answer; it never sees
 * a viewer window's.
 */
import { cancelContainerUnlock, unlockContainer, UnlockFailure, type UnlockOutcome } from '#lib/tauri-commands/index.js'
import { failureOf } from '#lib/ipc/typed-failure.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { containerName } from '#lib/file-explorer/pane/dialogs/unlock-flow.svelte.js'
import type { LockedContainer } from '#lib/ipc/bindings.js'
import type { UnlockRequest } from './viewer-open-failure'

const log = getAppLogger('viewer')

/** What `UnlockDialog` draws. */
export interface ViewerUnlockPrompt {
  container: LockedContainer
  /** The archive file ("photos.zip") or the repo folder, as a person knows it. */
  name: string
  wrongAttempt: boolean
  checking: boolean
  unreachable: boolean
  rejections: number
}

interface ViewerUnlockDeps {
  /** The file the window opens: the container's volume resolves from it. */
  getPath: () => string
  /** The volume the window opened the file on (the archive's parent volume). */
  getVolumeId: () => string
  /** Re-runs the open once the container has the password. */
  retryOpen: () => Promise<void>
}

export function createViewerUnlock(deps: ViewerUnlockDeps) {
  let prompt = $state<ViewerUnlockPrompt | null>(null)
  /** The unlock in flight, so a cancel can drop it and a late answer is ignored. */
  let pendingUnlockId: string | null = null

  /** Cancels the check in flight, if any, so its backend work stops and its late answer is ignored. */
  function dropPendingCheck(): void {
    if (pendingUnlockId === null) return
    const unlockId = pendingUnlockId
    pendingUnlockId = null
    void cancelContainerUnlock(unlockId)
  }

  /** Shows the prompt for what the open met, dropping a check a fresh prompt supersedes. A re-raise after a refused
   *  archive password arrives in its retry state. */
  function raise(request: UnlockRequest): void {
    dropPendingCheck()
    prompt = {
      container: request.container,
      name: containerName(request.container, deps.getPath()),
      wrongAttempt: request.wrongAttempt,
      checking: false,
      unreachable: false,
      rejections: 0,
    }
  }

  /** Hands the password over, then retries the open, or re-arms the prompt if a repo refused it. */
  async function submit(answer: { password: string; remember: boolean }): Promise<void> {
    const current = prompt
    if (!current || current.checking) return
    const unlockId = crypto.randomUUID()
    pendingUnlockId = unlockId
    prompt = { ...current, checking: true, unreachable: false }

    let outcome: UnlockOutcome | null = null
    try {
      outcome = await unlockContainer({
        parentVolumeId: deps.getVolumeId(),
        path: deps.getPath(),
        password: answer.password,
        remember: answer.remember,
        unlockId,
      })
    } catch (err) {
      const refusal = failureOf(UnlockFailure, err)
      log.warn('Viewer unlock didn’t reach the container ({reason}): {path}', {
        reason: refusal?.type ?? 'unexpected',
        path: deps.getPath(),
      })
    }

    // Cancelled or re-raised while it ran: not ours to act on.
    if (pendingUnlockId !== unlockId) return
    pendingUnlockId = null

    if (outcome === 'stored' || outcome === 'unlocked') {
      prompt = null
      await deps.retryOpen()
      return
    }
    if (outcome === 'wrongPassword') {
      prompt = { ...current, checking: false, wrongAttempt: true, rejections: current.rejections + 1 }
      return
    }
    // It never reached the container, so it said nothing about the password: keep it and say so.
    prompt = { ...current, checking: false, unreachable: true }
  }

  /** Closes the prompt, dropping a check in flight. Leaves the container's password alone. */
  function cancel(): void {
    dropPendingCheck()
    prompt = null
  }

  return {
    /** The prompt to draw, or `null` when none is up. */
    get prompt(): ViewerUnlockPrompt | null {
      return prompt
    },
    raise,
    submit,
    cancel,
  }
}
