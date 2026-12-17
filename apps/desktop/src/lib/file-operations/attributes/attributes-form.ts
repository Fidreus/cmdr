/**
 * The Change attributes dialog's state, pure: every control's starting state over the selection,
 * what the person touched, the octal and symbolic readouts, and the change it all adds up to.
 *
 * Each control is tri-state (`on` / `off` / `mixed` over the selection) and remembers whether
 * the person TOUCHED it. Only touched controls change anything, so two files whose modes differ
 * keep their difference in every bit nobody clicked. The frontend never computes a file's result:
 * it sends the per-bit change, and Rust applies it to each item (`AttributeChange::target`).
 * Rules and why: `DETAILS.md` here.
 */

import type { AttributesOverview, BitSummary } from '#lib/ipc/bindings.js'

/** A control's state over the selection. */
export type Tri = BitSummary

/** What the person did to a control: nothing yet, or set it on or off for every item. */
type Touch = 'untouched' | 'on' | 'off'

interface Control {
  readonly start: Tri
  readonly touch: Touch
}

/** macOS's two flags a person sets. */
export type FlagName = 'locked' | 'hidden'
/** The four DOS attributes. */
export type DosName = 'readOnly' | 'hidden' | 'system' | 'archive'

/** Which control. A mode bit is its value (`0o400` is the owner's Read). */
export type ControlKey =
  | { kind: 'mode'; bit: number }
  | { kind: 'flag'; name: FlagName }
  | { kind: 'dos'; name: DosName }

/** What a change also reaches inside the selected folders. */
export type InsideChoice = 'files' | 'folders' | 'both'

/** The nine `rwx` bits, owner first, in grid order (row: who, column: Read, Write, Execute). */
export const PERMISSION_ROWS = [
  [0o400, 0o200, 0o100],
  [0o040, 0o020, 0o010],
  [0o004, 0o002, 0o001],
] as const
/** Setuid, setgid, and sticky. */
export const SPECIAL_BITS = [0o4000, 0o2000, 0o1000] as const
const ALL_MODE_BITS = [...SPECIAL_BITS, ...PERMISSION_ROWS.flat()]
const OWNER_READ = 0o400
const OWNER_EXECUTE = 0o100

/** The dialog's whole state. Immutable: every edit answers a new form. */
export interface AttributesForm {
  readonly mode: ReadonlyMap<number, Control>
  readonly flags: Readonly<Record<FlagName, Control>>
  readonly dos: Readonly<Record<DosName, Control>>
  /** What the octal field shows while the person types into it; `null` shows the boxes' value. */
  readonly octalDraft: string | null
  /** `chmod X`: Execute lands on folders, and on files that already have it. */
  readonly smartExecute: boolean
  /** Also change what's inside the selected folders, and which items there. */
  readonly inside: InsideChoice | null
}

/** The change the dialog confirms: only what the person touched, per class the selection offers. */
export interface AttributeChangeRequest {
  /** Mode bits to turn on, and to turn off (never overlapping). */
  modeOn: number
  modeOff: number
  flagsOn: FlagName[]
  flagsOff: FlagName[]
  dosOn: DosName[]
  dosOff: DosName[]
  smartExecute: boolean
  inside: InsideChoice | null
}

const untouched = (start: Tri): Control => ({ start, touch: 'untouched' })

/** A fresh form over the selection the overview describes: nothing touched. */
export function formFromOverview(overview: AttributesOverview): AttributesForm {
  const a = overview.attributes
  const mode = new Map<number, Control>()
  for (const bit of ALL_MODE_BITS) {
    mode.set(bit, untouched(a.modeMixed & bit ? 'mixed' : a.modeOn & bit ? 'on' : 'off'))
  }
  return {
    mode,
    flags: { locked: untouched(a.locked), hidden: untouched(a.hidden) },
    dos: {
      readOnly: untouched(a.dosReadOnly ?? 'off'),
      hidden: untouched(a.dosHidden),
      system: untouched(a.dosSystem),
      archive: untouched(a.dosArchive),
    },
    octalDraft: null,
    smartExecute: false,
    inside: null,
  }
}

function control(form: AttributesForm, key: ControlKey): Control {
  switch (key.kind) {
    case 'mode':
      return form.mode.get(key.bit) ?? untouched('off')
    case 'flag':
      return form.flags[key.name]
    case 'dos':
      return form.dos[key.name]
  }
}

/** What a control shows: its touch, or the selection's state when untouched. */
export function shown(form: AttributesForm, key: ControlKey): Tri {
  const c = control(form, key)
  return c.touch === 'untouched' ? c.start : c.touch
}

/** A control set to show `next`: untouched again when that's how it started. */
function settled(c: Control, next: Tri): Control {
  if (next === c.start || next === 'mixed') return untouched(c.start)
  return { start: c.start, touch: next }
}

function withControl(form: AttributesForm, key: ControlKey, next: Control): AttributesForm {
  switch (key.kind) {
    case 'mode': {
      const mode = new Map(form.mode)
      mode.set(key.bit, next)
      return { ...form, mode }
    }
    case 'flag':
      return { ...form, flags: { ...form.flags, [key.name]: next } }
    case 'dos':
      return { ...form, dos: { ...form.dos, [key.name]: next } }
  }
}

/**
 * A click (or Space) on a control. A box that started mixed goes mixed → on → off → mixed; one
 * that started on or off flips between the two. Back at its start, it's untouched again. Ends any
 * octal typing: the field shows the boxes again.
 */
export function cycle(form: AttributesForm, key: ControlKey): AttributesForm {
  const c = control(form, key)
  const now = shown(form, key)
  const next: Tri =
    c.start === 'mixed' ? (now === 'mixed' ? 'on' : now === 'on' ? 'off' : 'mixed') : now === 'on' ? 'off' : 'on'
  return { ...withControl(form, key, settled(c, next)), octalDraft: null }
}

const FULL_OCTAL = /^[0-7]{3,4}$/

/**
 * Text typed into the octal field. Three or four octal digits set every bit they cover (three:
 * the nine `rwx` bits, specials as they are; four: all twelve), and nothing they cover is mixed
 * after. Anything else (a partial `7`, an `8`, a `–` left in) isn't a full mode yet: the boxes
 * keep their last state, and the field keeps what was typed.
 */
export function typeOctal(form: AttributesForm, text: string): AttributesForm {
  const typed = text.trim()
  if (!FULL_OCTAL.test(typed)) return { ...form, octalDraft: text }
  const value = parseInt(typed, 8)
  const bits = typed.length === 4 ? ALL_MODE_BITS : PERMISSION_ROWS.flat()
  const mode = new Map(form.mode)
  for (const bit of bits) {
    const c = mode.get(bit) ?? untouched('off')
    const wanted: Tri = value & bit ? 'on' : 'off'
    mode.set(bit, wanted === c.start ? untouched(c.start) : { start: c.start, touch: wanted })
  }
  return { ...form, mode, octalDraft: text }
}

/** The octal field leaves focus: it shows the boxes' value again, whatever was left typed. */
export function settleOctal(form: AttributesForm): AttributesForm {
  return form.octalDraft === null ? form : { ...form, octalDraft: null }
}

/** One octal digit over `bits` (high to low): `–` when any of them is mixed. */
function digit(form: AttributesForm, bits: readonly number[]): string {
  let value = 0
  for (const bit of bits) {
    const state = shown(form, { kind: 'mode', bit })
    if (state === 'mixed') return '–'
    if (state === 'on') value |= bit
  }
  const lowest = Math.min(...bits)
  return String(value / lowest)
}

/**
 * The boxes' mode in octal: `755`, `4755` when a special bit is on or mixed, a `–` in each digit
 * with a mixed bit (`7–5`).
 */
export function octalOf(form: AttributesForm): string {
  const rows = PERMISSION_ROWS.map((row) => digit(form, row)).join('')
  const special = digit(form, SPECIAL_BITS)
  return special === '0' ? rows : special + rows
}

/** What the octal field shows: what's being typed, else the boxes' value. */
export function octalText(form: AttributesForm): string {
  return form.octalDraft ?? octalOf(form)
}

/** Whether the field holds something that isn't a full mode (shown as not yet applied). */
export function octalIsPartial(form: AttributesForm): boolean {
  return form.octalDraft !== null && !FULL_OCTAL.test(form.octalDraft.trim())
}

/**
 * The boxes' mode as `ls -l` spells it (`rwxr-xr-x`), with `?` for a mixed bit. The execute slot
 * carries setuid, setgid, and sticky the way `ls` does (`s`/`S`, `t`/`T`). Not `–`: a hyphen
 * already means "off" here.
 */
export function symbolicOf(form: AttributesForm): string {
  const bit = (b: number): Tri => shown(form, { kind: 'mode', bit: b })
  const plain = (b: number, letter: string): string => {
    const s = bit(b)
    return s === 'mixed' ? '?' : s === 'on' ? letter : '-'
  }
  const execute = (x: number, special: number, on: string, offWithSpecial: string): string => {
    const xs = bit(x)
    const ss = bit(special)
    if (xs === 'mixed' || ss === 'mixed') return '?'
    if (ss === 'on') return xs === 'on' ? on : offWithSpecial
    return xs === 'on' ? 'x' : '-'
  }
  const [owner, group, others] = PERMISSION_ROWS
  const [setuid, setgid, sticky] = SPECIAL_BITS
  return [
    plain(owner[0], 'r'),
    plain(owner[1], 'w'),
    execute(owner[2], setuid, 's', 'S'),
    plain(group[0], 'r'),
    plain(group[1], 'w'),
    execute(group[2], setgid, 's', 'S'),
    plain(others[0], 'r'),
    plain(others[1], 'w'),
    execute(others[2], sticky, 't', 'T'),
  ].join('')
}

/** Whether a special bit is on, mixed, or touched: the "Special" row then starts open. */
export function hasSpecials(form: AttributesForm): boolean {
  return SPECIAL_BITS.some((bit) => shown(form, { kind: 'mode', bit }) !== 'off')
}

/** Smart execute on or off. */
export function withSmartExecute(form: AttributesForm, smartExecute: boolean): AttributesForm {
  return { ...form, smartExecute }
}

/** "Also change what's inside" on (with which items) or off. */
export function withInside(form: AttributesForm, inside: InsideChoice | null): AttributesForm {
  return { ...form, inside }
}

/**
 * The change the touched controls add up to, limited to what the selection offers (a DOS-only
 * share sends no mode bits). Smart execute and "inside" ride along as they are.
 */
export function changeOf(form: AttributesForm, overview: AttributesOverview): AttributeChangeRequest {
  const a = overview.attributes
  const change: AttributeChangeRequest = {
    modeOn: 0,
    modeOff: 0,
    flagsOn: [],
    flagsOff: [],
    dosOn: [],
    dosOff: [],
    smartExecute: a.canChangeMode && form.smartExecute,
    inside: overview.attributes.folders > 0 ? form.inside : null,
  }
  if (a.canChangeMode) {
    for (const [bit, c] of form.mode) {
      if (c.touch === 'on') change.modeOn |= bit
      if (c.touch === 'off') change.modeOff |= bit
    }
  }
  const flagOffered: Record<FlagName, boolean> = { locked: a.canChangeLocked, hidden: a.canChangeHidden }
  for (const name of ['locked', 'hidden'] as const) {
    const touch = form.flags[name].touch
    if (!flagOffered[name] || touch === 'untouched') continue
    ;(touch === 'on' ? change.flagsOn : change.flagsOff).push(name)
  }
  if (a.canChangeDos) {
    for (const name of ['readOnly', 'hidden', 'system', 'archive'] as const) {
      // Read-only lands on files only: with none selected, it has nothing to say.
      if (name === 'readOnly' && a.dosReadOnly === null) continue
      const touch = form.dos[name].touch
      if (touch === 'untouched') continue
      ;(touch === 'on' ? change.dosOn : change.dosOff).push(name)
    }
  }
  return change
}

/** Whether the change touches nothing at all (Change stays off). */
export function isEmptyChange(change: AttributeChangeRequest): boolean {
  return (
    change.modeOn === 0 &&
    change.modeOff === 0 &&
    change.flagsOn.length === 0 &&
    change.flagsOff.length === 0 &&
    change.dosOn.length === 0 &&
    change.dosOff.length === 0
  )
}

/**
 * The `chmod -R 644` trap: the change takes Read or Execute away from the owner, and folders
 * take it (a selected folder always does). A folder without them locks its owner out of what's
 * inside. Undo fixes it, but the person shouldn't need it.
 */
export function locksOwnerOut(change: AttributeChangeRequest, overview: AttributesOverview): boolean {
  if (overview.attributes.folders === 0) return false
  return (change.modeOff & (OWNER_READ | OWNER_EXECUTE)) !== 0
}
