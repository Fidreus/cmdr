import { describe, expect, it } from 'vitest'
import { pickLocalSigning, type LocalSigningFacts } from './local-release-signing.ts'

const DEVELOPER_ID = 'Developer ID Application: Example Company (TEAM123456)'
const BOTH = `  1) AAAA "${DEVELOPER_ID}"\n  2) BBBB "Cmdr Dev"\n     2 valid identities found\n`
const DEV_ONLY = '  1) BBBB "Cmdr Dev"\n     1 valid identities found\n'

function facts(over: Partial<LocalSigningFacts> = {}): LocalSigningFacts {
  return {
    args: ['build'],
    platform: 'darwin',
    env: {},
    configuredIdentity: DEVELOPER_ID,
    identities: BOTH,
    srcTauriDir: '/repo/apps/desktop/src-tauri',
    ...over,
  }
}

describe('pickLocalSigning', () => {
  it('signs a local release build with the release entitlements and the profile when Developer ID is here', () => {
    const got = pickLocalSigning(facts())
    expect(got.kind).toBe('release')
    expect(got.kind === 'release' && got.overlay).toEqual({
      bundle: {
        macOS: {
          entitlements: '/repo/apps/desktop/src-tauri/Entitlements.release.plist',
          files: { 'embedded.provisionprofile': '/repo/apps/desktop/src-tauri/macos/embedded.provisionprofile' },
        },
      },
    })
  })

  it('falls back to Cmdr Dev, with no release keys, when Developer ID is missing', () => {
    const got = pickLocalSigning(facts({ identities: DEV_ONLY }))
    expect(got.kind).toBe('fallback')
    expect(got.kind === 'fallback' && got.overlay).toEqual({ bundle: { macOS: { signingIdentity: 'Cmdr Dev' } } })
    expect(got.kind === 'fallback' && got.note).toContain('no agent grant store')
  })

  it('falls back to ad hoc when neither identity is here (or `security` failed)', () => {
    const got = pickLocalSigning(facts({ identities: '' }))
    expect(got.kind === 'fallback' && got.overlay).toEqual({ bundle: { macOS: { signingIdentity: '-' } } })
  })

  it('needs the identity by its quoted name, never a prefix', () => {
    const prefixOnly = `  1) AAAA "${DEVELOPER_ID} (expired)"\n`
    expect(pickLocalSigning(facts({ identities: prefixOnly })).kind).toBe('fallback')
  })

  it.each([
    ['dev', facts({ args: ['dev'] })],
    ['a build that bundles nothing (CI compile, E2E)', facts({ args: ['build', '--no-bundle'] })],
    ['an E2E build', facts({ env: { CMDR_E2E_BUILD: '1' } })],
    ['Windows', facts({ platform: 'win32' })],
    ['Linux', facts({ platform: 'linux' })],
    ['a caller who chose another identity', facts({ env: { APPLE_SIGNING_IDENTITY: 'Some Other Identity' } })],
  ])('leaves %s untouched', (_name, input) => {
    expect(pickLocalSigning(input)).toEqual({ kind: 'untouched' })
  })

  it('still applies the release signing when the caller names the configured identity', () => {
    expect(pickLocalSigning(facts({ env: { APPLE_SIGNING_IDENTITY: DEVELOPER_ID } })).kind).toBe('release')
  })
})
