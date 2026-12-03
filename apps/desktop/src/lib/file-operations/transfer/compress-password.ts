/**
 * The pure rules for the Compress dialog's "Protect with a password" choice.
 *
 * The password lives only in `TransferDialog`'s local state (see
 * `CompressEncryptionControl.svelte`) and rides one confirm payload to dispatch.
 * Nothing here logs, stores, or mirrors it.
 */

import type { CompressFormat } from './compress-format'

/** What the person has typed into the password section. */
interface CompressPasswordInput {
  /** The "Protect with a password" box. */
  enabled: boolean
  password: string
  confirm: string
  /** The password shows as plain text, so the person can see a typo: no confirmation field. */
  revealed?: boolean
}

/** Why a confirm must wait, or `null` when the section is fine (or off). */
export function compressPasswordProblem(input: CompressPasswordInput): 'empty' | 'mismatch' | null {
  if (!input.enabled) return null
  if (input.password.length === 0) return 'empty'
  if (!input.revealed && input.password !== input.confirm) return 'mismatch'
  return null
}

/** The password a confirm carries: only for a compress, only when the box is ticked and valid. */
export function compressPasswordForConfirm(input: CompressPasswordInput, isCompress: boolean): string | undefined {
  if (!isCompress || !input.enabled) return undefined
  return compressPasswordProblem(input) === null ? input.password : undefined
}

/**
 * What a protected compress carries to dispatch: the password, and whether a 7z also hides its filenames.
 * `null` for an unprotected compress or any other op. `encryptFilenames` is only ever `true` for a 7z
 * with the protect box ticked: a zip has no header to encrypt, whatever a stale box says.
 */
export function compressEncryptionForConfirm(
  input: CompressPasswordInput & { format: CompressFormat; encryptFilenames: boolean },
  isCompress: boolean,
): { password: string; encryptFilenames: boolean } | null {
  const password = compressPasswordForConfirm(input, isCompress)
  if (password === undefined) return null
  return { password, encryptFilenames: input.format === '7z' && input.encryptFilenames }
}
