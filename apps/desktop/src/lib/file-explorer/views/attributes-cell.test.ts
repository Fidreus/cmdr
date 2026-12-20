import { describe, expect, it } from 'vitest'
import { attributesCellText, permissionsMode } from './attributes-cell'
import { DOS_ATTRIBUTE, USER_FLAG } from './listed-flags'

describe('permissionsMode', () => {
  it('words the nine rwx characters', () => {
    expect(permissionsMode(0o644)).toBe('rw-r--r--')
    expect(permissionsMode(0o755)).toBe('rwxr-xr-x')
    expect(permissionsMode(0o400)).toBe('r--------')
  })

  it('swaps in s, S, t, and T for setuid, setgid, and sticky', () => {
    expect(permissionsMode(0o4755)).toBe('rwsr-xr-x')
    expect(permissionsMode(0o4644)).toBe('rwSr--r--')
    expect(permissionsMode(0o2755)).toBe('rwxr-sr-x')
    expect(permissionsMode(0o2745)).toBe('rwxr-Sr-x')
    expect(permissionsMode(0o1777)).toBe('rwxrwxrwt')
    expect(permissionsMode(0o1776)).toBe('rwxrwxrwT')
  })

  it('says nothing for 0, a row with no permission concept', () => {
    expect(permissionsMode(0)).toBe('')
  })
})

describe('attributesCellText', () => {
  it('shows the mode alone for a plain local row', () => {
    const cell = attributesCellText(0o644, null)
    expect(cell.text).toBe('rw-r--r--')
    expect(cell.letters).toBe('')
    expect(cell.tooltip).toBe('Permissions: rw-r--r--')
  })

  it('adds user-flag letters after a space, in the fixed order', () => {
    const cell = attributesCellText(0o644, {
      user: USER_FLAG.noDump | USER_FLAG.hidden | USER_FLAG.locked | USER_FLAG.appendOnly,
    })
    expect(cell.letters).toBe('LHAN')
    expect(cell.text).toBe('rw-r--r-- LHAN')
    expect(cell.flagWords).toBe('Locked, Hidden, Append-only, No-dump')
    expect(cell.tooltip).toBe('Permissions: rw-r--r--\nFlags: Locked, Hidden, Append-only, No-dump')
  })

  it('shows DOS letters alone on an SMB row with no mode', () => {
    const cell = attributesCellText(0, { dos: DOS_ATTRIBUTE.readOnly | DOS_ATTRIBUTE.hidden | DOS_ATTRIBUTE.archive })
    expect(cell.mode).toBe('')
    expect(cell.text).toBe('RHA')
    expect(cell.flagWords).toBe('Read-only, Hidden, Archive')
  })

  it('reads a DOS row with no letters set, and a row with no facts at all, as empty', () => {
    expect(attributesCellText(0, { dos: 0 }).text).toBe('')
    expect(attributesCellText(0, null).text).toBe('')
    expect(attributesCellText(0, undefined).tooltip).toBe('')
  })

  it('letters DOS System as S', () => {
    expect(attributesCellText(0, { dos: DOS_ATTRIBUTE.system }).text).toBe('S')
  })
})
