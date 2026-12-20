/**
 * Named bits of a row's `listedFlags` (`FileEntry.listedFlags`). The bindings carry the raw
 * `u8`; these mirror the layouts documented on `UserFlags` (`crates/cmdr-fs/src/metadata/flags.rs`)
 * and `DosAttributes` (`attributes.rs`). ❌ No component tests a bare number.
 */

/** BSD user flags a local macOS row wears. `SF_*` system flags are never in the set. */
export const USER_FLAG = {
  hidden: 1 << 0,
  locked: 1 << 1,
  appendOnly: 1 << 2,
  noDump: 1 << 3,
} as const

/** DOS attributes an SMB row wears. */
export const DOS_ATTRIBUTE = {
  readOnly: 1 << 0,
  hidden: 1 << 1,
  system: 1 << 2,
  archive: 1 << 3,
} as const

/** Whether `bits` carries `flag`. */
export function hasFlag(bits: number, flag: number): boolean {
  return (bits & flag) !== 0
}
