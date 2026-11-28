import { describe, it, expect } from 'vitest'
import { compressEncryptionForConfirm, compressPasswordProblem } from './compress-password'

const ready = {
  enabled: true,
  password: 'test-pass',
  confirm: 'test-pass',
  format: '7z' as const,
  encryptFilenames: true,
}

describe('compressEncryptionForConfirm', () => {
  it('carries the filename choice only for a protected 7z', () => {
    expect(compressEncryptionForConfirm(ready, true)).toEqual({ password: 'test-pass', encryptFilenames: true })
    expect(compressEncryptionForConfirm({ ...ready, encryptFilenames: false }, true)).toEqual({
      password: 'test-pass',
      encryptFilenames: false,
    })
  })

  it('never says encrypt filenames for a zip, whatever a stale box holds', () => {
    expect(compressEncryptionForConfirm({ ...ready, format: 'zip' }, true)).toEqual({
      password: 'test-pass',
      encryptFilenames: false,
    })
  })

  it('is null when unprotected, invalid, or not a compress', () => {
    expect(compressEncryptionForConfirm({ ...ready, enabled: false }, true)).toBeNull()
    expect(compressEncryptionForConfirm({ ...ready, confirm: 'other' }, true)).toBeNull()
    expect(compressEncryptionForConfirm(ready, false)).toBeNull()
  })
})

describe('compressPasswordProblem', () => {
  it('asks for the password typed twice while it is hidden', () => {
    expect(compressPasswordProblem({ enabled: true, password: 'one', confirm: 'two' })).toBe('mismatch')
  })

  it('needs no confirmation while the password is shown', () => {
    expect(compressPasswordProblem({ enabled: true, password: 'one', confirm: '', revealed: true })).toBeNull()
  })

  it('still needs a password while it is shown', () => {
    expect(compressPasswordProblem({ enabled: true, password: '', confirm: '', revealed: true })).toBe('empty')
  })
})
