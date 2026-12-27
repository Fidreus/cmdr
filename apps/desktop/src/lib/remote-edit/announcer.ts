/** The way to this feature's live region, which `RemoteEditDialogs.svelte` mounts for good. */
import { tString } from '#lib/intl/messages.svelte.js'

let speak: ((message: string) => void) | null = null

export function registerEditAnnouncer(next: (message: string) => void): () => void {
  speak = next
  return () => {
    if (speak === next) speak = null
  }
}

/** For problems only, ❌ never for an upload that goes well: an editor may save every few seconds. */
export function announceEdit(fileName: string, state: string): void {
  speak?.(tString('remoteEdit.announce.problem', { fileName, state }))
}
