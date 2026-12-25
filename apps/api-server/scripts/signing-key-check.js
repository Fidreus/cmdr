/** The pure half of `check-signing-key.js`: the app's public key, and whether an answer was signed with it. */

import * as ed from '@noble/ed25519'

/**
 * The public half the app holds under `kid`, read out of `verification.rs`, or `null`.
 * `list` is `PRODUCTION_KEYS` or `DEV_KEYS`.
 */
export function publicKeyInApp(source, list, kid) {
  const entries = source.split(`const ${list}: &[TrustedKey] = &[`)[1]?.split('\n];')[0] ?? ''
  const entry = entries.split('TrustedKey {').find((part) => part.includes(`kid: "${kid}"`))
  return entry?.match(/public_key_hex: "([0-9a-f]{64})"/)?.[1] ?? null
}

/** Whether `signedAnswer` names `kid`, answers this `nonce`, and holds against `publicKeyHex`, checked like the app does. */
export async function isSignedWith({ signedAnswer, kid, nonce, publicKeyHex }) {
  if (!signedAnswer) return false
  const payload = Buffer.from(signedAnswer.payload, 'base64')
  const answer = JSON.parse(payload.toString('utf8'))
  if (answer.kid !== kid || answer.nonce !== nonce) return false
  const message = Buffer.concat([Buffer.from(`cmdr-validation-answer-v2\n${kid}\n`), payload])
  return await ed.verifyAsync(Buffer.from(signedAnswer.signature, 'base64'), message, Buffer.from(publicKeyHex, 'hex'))
}
