/**
 * Which key signs licenses and `/validate` answers. A leaf: configuration in, signer out.
 *
 * Every signing key has a key id (`kid`), and the app compiles in the public half under the same id
 * (`apps/desktop/src-tauri/src/licensing/verification.rs`). ❌ Never reuse or reassign a kid: it names
 * one key for good. Making and rotating keys: `docs/guides/rotating-license-keys.md`.
 */

import type { Bindings } from '../types'

/** The key every license in the two-part format is signed with, and the one that signs by default. */
export const legacyKid = 'k1'

export interface LicenseSigner {
  kid: string
  privateKeyHex: string
}

type SigningEnv = Pick<Bindings, 'ED25519_PRIVATE_KEY' | 'ED25519_PRIVATE_KEY_K2' | 'LICENSE_SIGNING_KID'>

/** Every key this server can sign with, by kid. A new pair gets a new line here and its own secret. */
const privateKeys: ReadonlyMap<string, (env: SigningEnv) => string | undefined> = new Map([
  [legacyKid, (env: SigningEnv) => env.ED25519_PRIVATE_KEY],
  ['k2', (env: SigningEnv) => env.ED25519_PRIVATE_KEY_K2],
])

/**
 * A secret as a private key, or `null` when it isn't one: 32 bytes as hex. ❌ Never hand the signer
 * anything else: its hex decoding turns a wrong paste into some other key, and buyers would get
 * licenses no app accepts.
 */
function readPrivateKey(secret: string | undefined): string | null {
  const hex = secret?.trim().toLowerCase() ?? ''
  return /^[0-9a-f]{64}$/.test(hex) ? hex : null
}

function signerFor(kid: string, env: SigningEnv): LicenseSigner | null {
  const privateKeyHex = readPrivateKey(privateKeys.get(kid)?.(env))
  if (!privateKeyHex) return null
  // The first key pasted in as another one: it would sign under a name no app knows it by.
  if (kid !== legacyKid && privateKeyHex === readPrivateKey(env.ED25519_PRIVATE_KEY)) return null
  return { kid, privateKeyHex }
}

function configuredKid(env: SigningEnv): string {
  return env.LICENSE_SIGNING_KID?.trim() || legacyKid
}

/**
 * The key that mints new licenses: `LICENSE_SIGNING_KID`, or `k1` when it's unset. Throws when that
 * key's secret is missing or isn't a key. ❌ Never fall back to another one: a half-done rotation that
 * quietly kept minting with a leaked key is worse than a purchase Paddle redelivers.
 */
export function mintingSigner(env: SigningEnv): LicenseSigner {
  const kid = configuredKid(env)
  const signer = signerFor(kid, env)
  if (!signer) {
    // Only what looks like an id goes into the message: it's logged, and a key can be pasted anywhere.
    const name = /^k\d{1,3}$/.test(kid) ? kid : '(not a key id)'
    throw new Error(`No usable private key configured for license signing key ${name}`)
  }
  return signer
}

/** How to sign one `/validate` answer: with the kid inside the signed bytes, or the way it always was. */
export interface ValidationSigning {
  signer: LicenseSigner
  format: 'keyed' | 'legacy'
}

/**
 * The key to sign a `/validate` answer with, for a client that trusts `trustedKids`: the minting key
 * if the client has it, else any other it has. A client that named none we hold gets the legacy
 * format, which every app version checks against `k1`. `null` when nothing can sign, and then the
 * answer goes out unsigned, so the app keeps its cached status.
 */
export function validationSigning(env: SigningEnv, trustedKids: string[]): ValidationSigning | null {
  for (const kid of [configuredKid(env), ...privateKeys.keys()]) {
    const signer = trustedKids.includes(kid) ? signerFor(kid, env) : null
    if (signer) return { signer, format: 'keyed' }
  }
  const signer = signerFor(legacyKid, env)
  return signer ? { signer, format: 'legacy' } : null
}

const maxTrustedKids = 16

/**
 * The `trustedKids` an app sends with `/activate` and `/validate`. Older apps send none, and a
 * malformed value reads as none: it only picks a signing key, so it's never a reason to refuse.
 */
export function parseTrustedKids(value: unknown): string[] {
  if (!Array.isArray(value) || value.length > maxTrustedKids) return []
  return value.filter((kid): kid is string => typeof kid === 'string')
}
