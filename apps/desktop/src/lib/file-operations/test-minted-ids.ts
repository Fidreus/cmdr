/** Test seam for the ids the setup dialogs mint themselves (`crypto.randomUUID()`): their scan
 *  preview id and their conflict-check id. Pinning it lets a test's scan events name the
 *  dialog's own preview, and its dispatch assertions expect a known id. */
import { vi, type MockInstance } from 'vitest'

let pinned: MockInstance<Crypto['randomUUID']> | null = null

/** Pins every `crypto.randomUUID()` to `id` until `unpinMintedIds()`. */
export function pinMintedIds(id: string): void {
  pinned = vi.spyOn(globalThis.crypto, 'randomUUID').mockReturnValue(id as ReturnType<Crypto['randomUUID']>)
}

/** Undoes `pinMintedIds`. */
export function unpinMintedIds(): void {
  pinned?.mockRestore()
  pinned = null
}
