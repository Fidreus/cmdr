import { readFileSync } from 'node:fs'
import * as ed from '@noble/ed25519'
import { describe, expect, it } from 'vitest'
import { signKeyedValidationAnswer, signValidationAnswer } from '../src/licensing/license'
import { isSignedWith, publicKeyInApp } from './signing-key-check.js'

const hex = (bytes) => Buffer.from(bytes).toString('hex')
const source = readFileSync(new URL('../../desktop/src-tauri/src/licensing/verification.rs', import.meta.url), 'utf8')

describe('publicKeyInApp', () => {
  it('reads each list of the real file on its own', async () => {
    const testOnlyKey = await ed.getPublicKeyAsync(Buffer.from('cmdr-TEST-ONLY-dev-license-key-2'))

    expect(publicKeyInApp(source, 'DEV_KEYS', 'k2')).toBe(hex(testOnlyKey))
    expect(publicKeyInApp(source, 'PRODUCTION_KEYS', 'k1')).toMatch(/^[0-9a-f]{64}$/)
    expect(publicKeyInApp(source, 'PRODUCTION_KEYS', 'k1')).not.toBe(publicKeyInApp(source, 'DEV_KEYS', 'k1'))
    expect(publicKeyInApp(source, 'PRODUCTION_KEYS', 'k2')).not.toBe(hex(testOnlyKey))
  })

  it('finds nothing for an id the list does not hold', () => {
    expect(publicKeyInApp(source, 'DEV_KEYS', 'k9')).toBeNull()
    expect(publicKeyInApp(source, 'NO_SUCH_LIST', 'k1')).toBeNull()
  })
})

describe('isSignedWith', () => {
  const nonce = '0123456789abcdef0123456789abcdef'
  const answer = {
    transactionId: 'manual-KEYCHECK',
    nonce,
    status: 'invalid',
    type: null,
    organizationName: null,
    expiresAt: null,
  }

  it('accepts the server’s answer signed with the key the app has, and nothing else', async () => {
    const [key, otherKey] = [ed.utils.randomSecretKey(), ed.utils.randomSecretKey()]
    const publicKeyHex = hex(await ed.getPublicKeyAsync(key))
    const check = (signedAnswer, asked = nonce) => isSignedWith({ signedAnswer, kid: 'k2', nonce: asked, publicKeyHex })
    const signedBy = (secret, kid = 'k2') =>
      signKeyedValidationAnswer(answer, { kid, privateKeyHex: hex(secret) }, new Date())

    expect(await check(await signedBy(key))).toBe(true)
    // The wrong secret pasted under the right name: what this check is for.
    expect(await check(await signedBy(otherKey))).toBe(false)
    expect(await check(await signedBy(key, 'k1'))).toBe(false)
    expect(await check(await signedBy(key), 'f'.repeat(32))).toBe(false)
    expect(await check(await signValidationAnswer(answer, hex(key), new Date()))).toBe(false)
    expect(await check(undefined)).toBe(false)
  })
})
