/**
 * The Server row of Settings > AI > Local LLM: the backend's `LocalServerState` (decided in
 * `src-tauri/src/ai/on_demand.rs`) turned into the row's words and its one button. Pure, so every
 * state is pinned by a test; `AiLocalSection.svelte` only renders it.
 *
 * One Stop model (`src-tauri/src/ai/DETAILS.md` § One model for Stop): Stop shows only while the
 * model is loaded or loading, and keeps it off until Start. An unloaded model offers Load now.
 */

import type { LocalServerState } from '#lib/ipc/bindings.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { formatDuration, seconds } from '#lib/units/index.js'

/** What the row's button does. `null`: no button (nothing installed). */
export type ServerRowAction = 'stop' | 'load' | 'retry' | 'start' | null

export interface ServerRowView {
  /** The status value, colored by state. */
  text: string
  /** The grey continuation after a "·", or empty. */
  detail: string
  action: ServerRowAction
}

export interface ServerRowInput {
  state: LocalServerState
  unloadsInSecs: number | null
  pid: number | null
  port: number | null
  /** The section's own Apply restart is between its Stop and its Start. */
  isRestarting: boolean
}

export function serverRowView({ state, unloadsInSecs, pid, port, isRestarting }: ServerRowInput): ServerRowView {
  if (isRestarting) return { text: tString('ai.local.statusRestarting'), detail: '', action: 'stop' }
  switch (state) {
    case 'loading':
      return { text: tString('ai.local.statusStarting'), detail: '', action: 'stop' }
    case 'running':
      return {
        text: tString('ai.local.statusRunning'),
        detail: runningDetail(unloadsInSecs, pid, port),
        action: 'stop',
      }
    case 'unloaded':
      return {
        text: tString('ai.local.statusUnloaded'),
        detail: tString('ai.local.statusUnloadedDetail'),
        action: 'load',
      }
    case 'failed':
      return {
        text: tString('ai.local.statusFailed'),
        detail: tString('ai.local.statusFailedDetail'),
        action: 'retry',
      }
    case 'stopped':
      return {
        text: tString('ai.local.statusStopped'),
        detail: tString('ai.local.statusStoppedDetail'),
        action: 'start',
      }
    case 'notInstalled':
      return { text: tString('ai.local.statusStopped'), detail: '', action: null }
  }
}

function runningDetail(unloadsInSecs: number | null, pid: number | null, port: number | null): string {
  const parts: string[] = []
  if (unloadsInSecs != null) {
    // Whole minutes, rounded up: a countdown ticking seconds would read as urgent.
    const minutes = Math.max(1, Math.ceil(unloadsInSecs / 60))
    parts.push(tString('ai.local.statusUnloadsIn', { duration: formatDuration(seconds(minutes * 60)) }))
  }
  if (pid != null) parts.push(`PID ${String(pid)}`)
  if (port != null) parts.push(`port ${String(port)}`)
  return parts.join(' · ')
}
