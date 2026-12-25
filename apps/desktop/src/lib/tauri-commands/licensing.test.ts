/**
 * `parseActivationError` reads every code the backend's `LicenseActivationError` sends, so the
 * license dialog words each one, ❌ never the generic fallback for a code it forgot.
 */

import { afterEach, describe, expect, it, vi } from 'vitest'
import { commands } from '#lib/ipc/bindings.js'
import { commitLicense, parseActivationError, verifyLicense } from './licensing'

afterEach(() => {
  vi.restoreAllMocks()
})

describe('parseActivationError', () => {
  it('reads a busy server, as an object and as the JSON string Tauri may send', () => {
    expect(parseActivationError({ code: 'serverBusy', status: 503 })?.code).toBe('serverBusy')
    expect(parseActivationError(JSON.stringify({ code: 'serverBusy', status: 429 }))?.code).toBe('serverBusy')
  })

  it('reads a code it knows and refuses one it doesn’t', () => {
    expect(parseActivationError({ code: 'shortCodeNotFound' })?.code).toBe('shortCodeNotFound')
    expect(parseActivationError({ code: 'somethingNew' })).toBeNull()
  })

  // The codes once got lost between the backend and here, so the dialog said "something went wrong"
  // for a typo, a busy server, and everything else. So this goes through the real wrappers.
  it('still reads the code after `verifyLicense` and `commitLicense` threw it', async () => {
    vi.spyOn(commands, 'verifyLicense').mockResolvedValue({ status: 'error', error: { code: 'unknownSigningKey' } })
    vi.spyOn(commands, 'commitLicense').mockResolvedValue({ status: 'error', error: { code: 'badSignature' } })

    const verifying: unknown = await verifyLicense('v2.k9.a.b').catch((e: unknown) => e)
    const committing: unknown = await commitLicense('v2.k9.a.b', null).catch((e: unknown) => e)

    expect(parseActivationError(verifying)?.code).toBe('unknownSigningKey')
    expect(parseActivationError(committing)?.code).toBe('badSignature')
  })
})
