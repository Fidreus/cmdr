/**
 * Check that the server holds the private half of a key the app trusts, before anything is minted with
 * it. Changes nothing: it asks for one signed `/validate` answer and checks it like the app does.
 *
 * Run: node scripts/check-signing-key.js --kid k2
 *
 * When to run it: docs/guides/rotating-license-keys.md § Switch to the backup.
 */

import { randomBytes } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { defaultApiUrl, die, parseArgs } from './admin-api.js'
import { isSignedWith, publicKeyInApp } from './signing-key-check.js'

const args = parseArgs(process.argv.slice(2), { known: ['kid', 'api'] })
if (!args.kid) die(`Which key? For example: node scripts/check-signing-key.js --kid k2`)

const apiUrl = args.api ?? defaultApiUrl
const list = apiUrl === defaultApiUrl ? 'PRODUCTION_KEYS' : 'DEV_KEYS'
const source = readFileSync(new URL('../../desktop/src-tauri/src/licensing/verification.rs', import.meta.url), 'utf8')
const publicKeyHex = publicKeyInApp(source, list, args.kid)
if (!publicKeyHex) die(`${list} in verification.rs has no ${args.kid}, so no app would accept it. Don't switch.`)

const nonce = randomBytes(16).toString('hex')
const response = await fetch(`${apiUrl}/validate`, {
  method: 'POST',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify({ transactionId: 'manual-KEYCHECK', nonce, trustedKids: [args.kid] }),
})
if (!response.ok) die(`${apiUrl} answered HTTP ${response.status}. Nothing was checked, try again.`)

const { signedAnswer } = await response.json()
if (!(await isSignedWith({ signedAnswer, kid: args.kid, nonce, publicKeyHex }))) {
  die(`${apiUrl} does NOT sign with the ${args.kid} the app trusts. Its secret is missing or wrong. Don't switch.`)
}
console.log(`${apiUrl} signs with the ${args.kid} the app trusts.`)
