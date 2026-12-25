/**
 * Generate an Ed25519 key pair for license signing.
 *
 *   node scripts/generate-keys.js                   the pair for local dev, or a first setup
 *   node scripts/generate-keys.js --offline-backup  the production backup: shown once, never saved
 *
 * IMPORTANT: Keep the private key SECRET. Never commit it.
 * The public key goes into the app. Rotating keys: docs/guides/rotating-license-keys.md
 */

import * as ed from '@noble/ed25519'
import { writeFileSync, mkdirSync } from 'fs'
import { createInterface } from 'readline/promises'

const verificationFile = 'apps/desktop/src-tauri/src/licensing/verification.rs'
const runbook = 'docs/guides/rotating-license-keys.md'

async function generatePair() {
  const privateKey = ed.utils.randomSecretKey()
  const publicKey = await ed.getPublicKeyAsync(privateKey)

  // A pair that can't sign and verify is worth finding now, not on the day it's needed.
  const probe = new TextEncoder().encode('cmdr key pair check')
  if (!(await ed.verifyAsync(await ed.signAsync(probe, privateKey), probe, publicKey))) {
    throw new Error("The new pair didn't verify its own signature. Don't use it.")
  }
  return {
    privateKeyHex: Buffer.from(privateKey).toString('hex'),
    publicKeyHex: Buffer.from(publicKey).toString('hex'),
  }
}

/** The terminal's second screen: what's shown there never reaches its scrollback or a saved window. */
const openSecondScreen = '\x1b[?1049h\x1b[H'
const closeSecondScreen = '\x1b[H\x1b[J\x1b[?1049l'

/** Shows the private key until Enter, then leaves only the public one behind. Writes no file. */
async function showOfflineBackup() {
  if (!process.stdin.isTTY || !process.stdout.isTTY) {
    throw new Error('The backup is only ever shown in a terminal. Run this without a pipe or a redirect.')
  }
  const { privateKeyHex, publicKeyHex } = await generatePair()
  const terminal = createInterface({ input: process.stdin, output: process.stdout })
  const hideKey = () => process.stdout.write(closeSecondScreen)
  process.stdout.write(openSecondScreen)
  // Ctrl+C skips the lines after `question`, and the key must not stay on screen then either.
  process.once('exit', hideKey)
  terminal.once('SIGINT', () => process.exit(1))
  console.log('PRIVATE KEY (into Bitwarden, and nowhere else):')
  console.log(privateKeyHex)
  await terminal.question('\nPress Enter once it is in Bitwarden. It disappears from here for good. ')
  terminal.close()
  process.off('exit', hideKey)
  hideKey()
  console.log('PUBLIC KEY (into the app):')
  console.log(publicKeyHex)
  console.log(`\nNothing was saved to disk. Next steps: ${runbook}`)
}

async function saveDevPair() {
  const { privateKeyHex, publicKeyHex } = await generatePair()

  console.log('Generated Ed25519 key pair:\n')
  console.log('PRIVATE KEY (keep secret):')
  console.log(privateKeyHex)
  console.log('\nPUBLIC KEY (goes into the app):')
  console.log(publicKeyHex)

  // Save to files
  mkdirSync('keys', { recursive: true })
  writeFileSync('keys/private.key', privateKeyHex)
  writeFileSync('keys/public.key', publicKeyHex)

  console.log('\nKeys saved to:')
  console.log('  - keys/private.key (DO NOT COMMIT)')
  console.log('  - keys/public.key')
  console.log('\nFor local dev:')
  console.log('1. Set ED25519_PRIVATE_KEY in apps/api-server/.dev.vars')
  console.log(`2. Paste the public key into the k1 entry of DEV_KEYS in ${verificationFile},`)
  console.log('   and into the pinned copy in verification_test.rs beside it')
  console.log('\nNever replace the production k1 entry: that invalidates every license already sold.')
  console.log(`A new production key is a new entry: ${runbook}`)
}

/** An option this doesn't know makes no key: a mistyped `--offline-backup` must not save one to disk. */
function pickRun(args) {
  if (args.length === 0) return saveDevPair
  if (args.length === 1 && args[0] === '--offline-backup') return showOfflineBackup
  throw new Error('The only option is --offline-backup. No key was made.')
}

async function main() {
  await pickRun(process.argv.slice(2))()
}

main().catch((error) => {
  console.error(error.message)
  process.exitCode = 1
})
