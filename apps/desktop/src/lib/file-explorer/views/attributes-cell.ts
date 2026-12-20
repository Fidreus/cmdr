/**
 * The Attributes cell's words: the single source for the cell, its hover text, and the measurer
 * (`measure-column-widths.ts`), so text and width can't drift apart.
 *
 * The backend sends facts (`permissions`, `listedFlags`); the wording is here. The cell reads
 * `rw-r--r-- LH`: the nine mode characters when the row has a permission concept, then the
 * short letters of the flags it wears.
 */

import type { ListedFlags } from '#lib/ipc/bindings.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { formatUnitList } from '#lib/intl/list-format.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'
import { DOS_ATTRIBUTE, hasFlag, USER_FLAG } from './listed-flags'

export interface AttributesCell {
  /** The `rw-r--r--` code, or `''` for a row with no permission concept (`permissions == 0`). */
  mode: string
  /** The flags' short letters, or `''` for a row wearing none. */
  letters: string
  /** What the cell shows: mode and letters, a space apart. */
  text: string
  /** The flag names spelled out ("Locked, Hidden"), or `''`. */
  flagWords: string
  /** The hover text: the permissions and the spelled-out flags, a line each. `''` for an empty cell. */
  tooltip: string
}

/** One flag's letter and word, in the order the cell lists them. */
interface FlagKeys {
  bit: number
  letter: MessageKey
  word: MessageKey
}

/** User flags, in cell order: Locked, Hidden, Append-only, No-dump. */
const USER_FLAG_KEYS: readonly FlagKeys[] = [
  {
    bit: USER_FLAG.locked,
    letter: 'fileExplorer.attributes.letter.userLocked',
    word: 'fileOperations.attributes.locked',
  },
  {
    bit: USER_FLAG.hidden,
    letter: 'fileExplorer.attributes.letter.userHidden',
    word: 'fileOperations.attributes.hidden',
  },
  {
    bit: USER_FLAG.appendOnly,
    letter: 'fileExplorer.attributes.letter.userAppendOnly',
    word: 'fileExplorer.attributes.appendOnly',
  },
  {
    bit: USER_FLAG.noDump,
    letter: 'fileExplorer.attributes.letter.userNoDump',
    word: 'fileExplorer.attributes.noDump',
  },
]

/** DOS attributes, in cell order: Read-only, Hidden, System, Archive. */
const DOS_FLAG_KEYS: readonly FlagKeys[] = [
  {
    bit: DOS_ATTRIBUTE.readOnly,
    letter: 'fileExplorer.attributes.letter.dosReadOnly',
    word: 'fileOperations.attributes.readOnly',
  },
  {
    bit: DOS_ATTRIBUTE.hidden,
    letter: 'fileExplorer.attributes.letter.dosHidden',
    word: 'fileOperations.attributes.hidden',
  },
  {
    bit: DOS_ATTRIBUTE.system,
    letter: 'fileExplorer.attributes.letter.dosSystem',
    word: 'fileOperations.attributes.system',
  },
  {
    bit: DOS_ATTRIBUTE.archive,
    letter: 'fileExplorer.attributes.letter.dosArchive',
    word: 'fileOperations.attributes.archive',
  },
]

const SETUID = 0o4000
const SETGID = 0o2000
const STICKY = 0o1000

/** One `rwx` triplet, the execute slot swapped for `special` (`s`/`t`, or its capital without execute) when set. */
function triplet(bits: number, special: { on: boolean; lower: string } | null): string {
  const r = bits & 0o4 ? 'r' : '-'
  const w = bits & 0o2 ? 'w' : '-'
  const executable = (bits & 0o1) !== 0
  let x = executable ? 'x' : '-'
  if (special?.on) x = executable ? special.lower : special.lower.toUpperCase()
  return r + w + x
}

/** The nine `rwx` characters, `s`/`S` for setuid and setgid and `t`/`T` for sticky. `''` for 0 (no permission concept). */
export function permissionsMode(permissions: number): string {
  if (permissions === 0) return ''
  return (
    triplet((permissions >> 6) & 0o7, { on: (permissions & SETUID) !== 0, lower: 's' }) +
    triplet((permissions >> 3) & 0o7, { on: (permissions & SETGID) !== 0, lower: 's' }) +
    triplet(permissions & 0o7, { on: (permissions & STICKY) !== 0, lower: 't' })
  )
}

function flagKeysOf(flags: ListedFlags | null | undefined): { keys: readonly FlagKeys[]; bits: number } {
  if (flags == null) return { keys: [], bits: 0 }
  if (flags.user !== undefined) return { keys: USER_FLAG_KEYS, bits: flags.user }
  return { keys: DOS_FLAG_KEYS, bits: flags.dos }
}

/** The Attributes cell for a row's `permissions` and `listedFlags`. */
export function attributesCellText(permissions: number, listedFlags: ListedFlags | null | undefined): AttributesCell {
  const mode = permissionsMode(permissions)
  const { keys, bits } = flagKeysOf(listedFlags)
  const worn = keys.filter((k) => hasFlag(bits, k.bit))
  const letters = worn.map((k) => tString(k.letter)).join('')
  const flagWords = formatUnitList(worn.map((k) => tString(k.word)))
  const text = [mode, letters].filter((part) => part !== '').join(' ')
  const tooltip = [
    mode !== '' ? tString('fileExplorer.attributes.tooltipPermissions', { mode }) : '',
    flagWords !== '' ? tString('fileExplorer.attributes.tooltipFlags', { flags: flagWords }) : '',
  ]
    .filter((line) => line !== '')
    .join('\n')
  return { mode, letters, text, flagWords, tooltip }
}
