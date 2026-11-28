/**
 * The pure rules for the Compress dialog's "Protect with a password" choice.
 *
 * The password lives only in `TransferDialog`'s local state (see
 * `CompressEncryptionControl.svelte`) and rides one confirm payload to dispatch.
 * Nothing here logs, stores, or mirrors it.
 */

/** What the person has typed into the password section. */
interface CompressPasswordInput {
  /** The "Protect with a password" box. */
  enabled: boolean
  password: string
  confirm: string
}

/** Why a confirm must wait, or `null` when the section is fine (or off). */
export function compressPasswordProblem(input: CompressPasswordInput): 'empty' | 'mismatch' | null {
  if (!input.enabled) return null
  if (input.password.length === 0) return 'empty'
  if (input.password !== input.confirm) return 'mismatch'
  return null
}

/** The password a confirm carries: only for a compress, only when the box is ticked and valid. */
export function compressPasswordForConfirm(input: CompressPasswordInput, isCompress: boolean): string | undefined {
  if (!isCompress || !input.enabled) return undefined
  return compressPasswordProblem(input) === null ? input.password : undefined
}
