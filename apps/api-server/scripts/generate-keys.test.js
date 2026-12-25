import { spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

const script = fileURLToPath(new URL('generate-keys.js', import.meta.url))

let folder

beforeEach(() => {
  folder = mkdtempSync(join(tmpdir(), 'cmdr-generate-keys-'))
})

afterEach(() => {
  rmSync(folder, { recursive: true, force: true })
})

/** Runs the script the way a redirect or a pipe would: with no terminal on either end. */
function run(...args) {
  const { status, stdout, stderr } = spawnSync(process.execPath, [script, ...args], { cwd: folder, encoding: 'utf8' })
  return { status, output: stdout + stderr }
}

const anyKey = /[0-9a-f]{64}/

describe('generate-keys', () => {
  it('never prints the backup into a pipe or a file', () => {
    const { status, output } = run('--offline-backup')

    expect(status).toBe(1)
    expect(output).toContain('terminal')
    expect(output).not.toMatch(anyKey)
    expect(existsSync(join(folder, 'keys'))).toBe(false)
  })

  it('makes no key for an option it does not know, so a typo cannot save the backup to disk', () => {
    for (const args of [['--ofline-backup'], ['offline-backup'], ['--offline-backup', '--save']]) {
      const { status, output } = run(...args)

      expect(status, args.join(' ')).toBe(1)
      expect(output).toContain('--offline-backup')
      expect(output).not.toMatch(anyKey)
      expect(existsSync(join(folder, 'keys'))).toBe(false)
    }
  })

  it('still saves the dev pair', () => {
    expect(run().status).toBe(0)
    expect(existsSync(join(folder, 'keys/private.key'))).toBe(true)
  })
})
