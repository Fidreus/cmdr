import { describe, expect, it } from 'vitest'
import { mintingSigner, parseTrustedKids, validationSigning } from './signing-keys'

const k1Only = { ED25519_PRIVATE_KEY: 'aa'.repeat(32) }
const both = { ...k1Only, ED25519_PRIVATE_KEY_K2: 'bb'.repeat(32) }
const rotated = { ...both, LICENSE_SIGNING_KID: 'k2' }

const k1 = { kid: 'k1', privateKeyHex: 'aa'.repeat(32) }
const k2 = { kid: 'k2', privateKeyHex: 'bb'.repeat(32) }

describe('mintingSigner', () => {
  it('mints with the first key until the configuration names another', () => {
    expect(mintingSigner(k1Only)).toEqual(k1)
    expect(mintingSigner({ ...k1Only, LICENSE_SIGNING_KID: '' })).toEqual(k1)
    // The backup's secret being there isn't a rotation yet.
    expect(mintingSigner(both)).toEqual(k1)
  })

  it('mints with the key the configuration names', () => {
    expect(mintingSigner(rotated)).toEqual(k2)
  })

  it('refuses to mint when the named key is missing or unknown, rather than using another', () => {
    expect(() => mintingSigner({ ...k1Only, LICENSE_SIGNING_KID: 'k2' })).toThrow()
    expect(() => mintingSigner({ ...both, LICENSE_SIGNING_KID: 'k9' })).toThrow()
  })

  it('refuses to mint with a secret that is no key, rather than signing with the garbage it decodes to', () => {
    const hex = 'bb'.repeat(32)
    for (const broken of ['not a key '.repeat(7).slice(0, 64), hex.slice(2), `${hex}bb`, `0x${hex.slice(2)}`, '   ']) {
      expect(() => mintingSigner({ ...rotated, ED25519_PRIVATE_KEY_K2: broken }), broken).toThrow()
      expect(() => mintingSigner({ ED25519_PRIVATE_KEY: broken }), broken).toThrow()
    }
  })

  it('reads a key pasted with whitespace around it', () => {
    expect(mintingSigner({ ...rotated, ED25519_PRIVATE_KEY_K2: ` ${k2.privateKeyHex}\n` })).toEqual(k2)
  })

  it('refuses the first key pasted in as the second, which every app would refuse', () => {
    expect(() => mintingSigner({ ...rotated, ED25519_PRIVATE_KEY_K2: k1.privateKeyHex.toUpperCase() })).toThrow()
    expect(mintingSigner({ ...both, ED25519_PRIVATE_KEY_K2: k1.privateKeyHex })).toEqual(k1)
  })

  it('never repeats a private key set as the key id by mistake', () => {
    let message = ''
    try {
      mintingSigner({ ...both, LICENSE_SIGNING_KID: k2.privateKeyHex })
    } catch (error) {
      message = String(error)
    }
    expect(message).toContain('signing key')
    expect(message).not.toContain(k2.privateKeyHex)
  })

  it('never puts a private key in the message when it refuses', () => {
    let message = ''
    try {
      mintingSigner({ ...both, LICENSE_SIGNING_KID: 'k9' })
    } catch (error) {
      message = String(error)
    }
    expect(message).toContain('k9')
    expect(message).not.toContain(k1.privateKeyHex)
    expect(message).not.toContain(k2.privateKeyHex)
  })
})

describe('validationSigning', () => {
  it('answers a client that named no keys the way it always did, before and after a rotation', () => {
    expect(validationSigning(k1Only, [])).toEqual({ signer: k1, format: 'legacy' })
    expect(validationSigning(rotated, [])).toEqual({ signer: k1, format: 'legacy' })
  })

  it('prefers the configured key among those the client trusts', () => {
    expect(validationSigning(both, ['k2', 'k1'])).toEqual({ signer: k1, format: 'keyed' })
    expect(validationSigning(rotated, ['k1', 'k2'])).toEqual({ signer: k2, format: 'keyed' })
  })

  it('uses another key the client trusts when it does not have the configured one', () => {
    expect(validationSigning(rotated, ['k1'])).toEqual({ signer: k1, format: 'keyed' })
    expect(validationSigning(both, ['k2'])).toEqual({ signer: k2, format: 'keyed' })
  })

  it('falls back to the old format when the client trusts no key we hold', () => {
    expect(validationSigning(k1Only, ['k2'])).toEqual({ signer: k1, format: 'legacy' })
    expect(validationSigning(k1Only, ['constructor'])).toEqual({ signer: k1, format: 'legacy' })
  })

  it('skips a secret that is no key', () => {
    expect(validationSigning({ ...rotated, ED25519_PRIVATE_KEY_K2: 'zz'.repeat(32) }, ['k1', 'k2'])).toEqual({
      signer: k1,
      format: 'keyed',
    })
    expect(validationSigning({ ED25519_PRIVATE_KEY: 'zz'.repeat(32) }, [])).toBeNull()
  })

  it('signs nothing for an old client once the first key is gone', () => {
    const lost = { ...rotated, ED25519_PRIVATE_KEY: '' }

    expect(validationSigning(lost, [])).toBeNull()
    expect(validationSigning(lost, ['k1', 'k2'])).toEqual({ signer: k2, format: 'keyed' })
  })
})

describe('parseTrustedKids', () => {
  it('takes the list the app sends', () => {
    expect(parseTrustedKids(['k1', 'k2'])).toEqual(['k1', 'k2'])
  })

  it('reads anything else as an app that named no keys', () => {
    expect(parseTrustedKids(undefined)).toEqual([])
    expect(parseTrustedKids(null)).toEqual([])
    expect(parseTrustedKids('k1')).toEqual([])
    expect(parseTrustedKids({ 0: 'k1' })).toEqual([])
    expect(parseTrustedKids([1, null, 'k1'])).toEqual(['k1'])
    expect(parseTrustedKids(Array(17).fill('k1'))).toEqual([])
  })
})
