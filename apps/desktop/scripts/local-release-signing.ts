// How a local macOS release build (`pnpm build`) signs: pure, so the choice is unit-testable.
// `tauri-wrapper.ts` feeds it the facts (the args, the env, `security find-identity`'s output) and
// passes the overlay it returns to Tauri as one more `-c`.
//
// With the Developer ID identity on this Mac, a local release build is what users get: the release
// entitlements plus the "Cmdr Developer ID" profile, so it uses the same keychain grant store
// (`docs/security.md` § Entitlements). Without it, the build signs with the self-signed "Cmdr Dev"
// identity (or ad hoc when that's missing too) and the empty `Entitlements.plist`, and has no
// grant store: a bundle claiming the release keys without our profile is killed at launch.

import { join } from 'path'

/** The identity the dev/E2E build signs with when nothing else is there (`e2e-build.go` uses it too). */
export const DEV_IDENTITY = 'Cmdr Dev'

export type LocalSigning =
  | { kind: 'untouched' }
  | { kind: 'release'; overlay: object; note: string }
  | { kind: 'fallback'; overlay: object; note: string }

export interface LocalSigningFacts {
  args: readonly string[]
  platform: NodeJS.Platform
  env: Readonly<Record<string, string | undefined>>
  /** `signingIdentity` from `tauri.macos.conf.json`: the Developer ID identity. */
  configuredIdentity: string
  /** `security find-identity -v -p codesigning`'s stdout, or '' when it couldn't run. */
  identities: string
  /** Absolute path of `apps/desktop/src-tauri`. */
  srcTauriDir: string
}

/** Whether `security find-identity` lists `identity` as a valid signing identity (by its quoted name). */
export function hasIdentity(identities: string, identity: string): boolean {
  return identities.includes(`"${identity}"`)
}

/**
 * Picks the signing for a `tauri build`. Untouched unless it's a macOS build that bundles (the CI
 * compile job and every E2E build pass `--no-bundle`, and the release pipeline's `sign` job runs
 * `tauri bundle` with its own overlay, outside this wrapper) and nobody chose an identity of their
 * own through `APPLE_SIGNING_IDENTITY`.
 */
export function pickLocalSigning(facts: LocalSigningFacts): LocalSigning {
  const { args, platform, env, configuredIdentity, identities, srcTauriDir } = facts
  if (platform !== 'darwin' || !args.includes('build') || args.includes('--no-bundle') || env.CMDR_E2E_BUILD) {
    return { kind: 'untouched' }
  }
  if (env.APPLE_SIGNING_IDENTITY && env.APPLE_SIGNING_IDENTITY !== configuredIdentity) {
    return { kind: 'untouched' }
  }
  if (hasIdentity(identities, configuredIdentity)) {
    return {
      kind: 'release',
      overlay: {
        bundle: {
          macOS: {
            entitlements: join(srcTauriDir, 'Entitlements.release.plist'),
            files: { 'embedded.provisionprofile': join(srcTauriDir, 'macos', 'embedded.provisionprofile') },
          },
        },
      },
      note: `Signing with "${configuredIdentity}" plus the release entitlements and profile, so this build uses the real agent grant store.`,
    }
  }
  const fallback = hasIdentity(identities, DEV_IDENTITY) ? DEV_IDENTITY : '-'
  const how = fallback === '-' ? 'ad hoc' : `with "${DEV_IDENTITY}"`
  return {
    kind: 'fallback',
    overlay: { bundle: { macOS: { signingIdentity: fallback } } },
    note: `No "${configuredIdentity}" identity on this Mac, so signing ${how}: this build has no agent grant store (docs/guides/apple-signing-and-notarization.md).`,
  }
}
