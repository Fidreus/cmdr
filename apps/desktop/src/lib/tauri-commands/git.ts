// Git browser commands and event listeners

import { commands, events } from '#lib/ipc/bindings.js'
import { forwardIpc, listenEvent, unwrapIpc } from './ipc-types'

/**
 * Returns the repo info for any path inside a worktree, or `null` if there's
 * no repo above it. The one-shot variant; `subscribeGitState` is the live channel.
 */
export const getGitRepoInfo = forwardIpc(() => commands.getGitRepoInfo)

/**
 * Subscribes a frontend pane to live `git-state-changed` events for the repo
 * at `repoRoot`. Returns the current `RepoInfo` synchronously so the chip
 * never sees an empty interim state.
 */
export const subscribeGitState = unwrapIpc(() => commands.subscribeGitState)

/** Drops one subscriber for the repo. The watcher itself stays alive until the last subscriber unsubscribes. */
export const unsubscribeGitState = forwardIpc(() => commands.unsubscribeGitState)

/**
 * Asks the backend to count the files changed by the `.git/commits/` rows at
 * `paths` and patch them into `listingId`'s listing; the rows come back as an
 * ordinary `directory-diff`.
 */
export const fillGitCommitCounts = forwardIpc(() => commands.fillGitCommitCounts)

/**
 * Asks the backend to count every row of a `.git/commits/` listing short enough
 * for Size sort. Answers at once: `counting` (rows arrive as `directory-diff`s),
 * `tooMany` (count only what's on screen), or `nothingToCount`.
 */
export const countAllGitCommits = forwardIpc(() => commands.countAllGitCommits)

/** Returns the per-entry status for a worktree, scoped by `dir`. */
export const getGitStatusForPaths = forwardIpc(() => commands.getGitStatusForPaths)

/**
 * Subscribes to live `git-state-changed` events emitted by the per-repo `.git/*`
 * watcher. The payload carries the repo root and a fresh `RepoInfo` snapshot.
 * The git store and the Full mode status column both listen and filter by repo root.
 */
export const onGitStateChanged = listenEvent(() => events.gitStateChanged)
