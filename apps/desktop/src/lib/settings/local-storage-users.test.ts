/* eslint-disable custom/no-isolated-tests -- it reads the frontend's SOURCE: its subject is which files write to localStorage, not what one module does */
/**
 * What the webview keeps is caches, rebuilt from the stores, so a settings file
 * (`src-tauri/src/settings_file/`) needn't carry any of it. Another user of `localStorage`
 * needs a decision, and one that holds a choice belongs in a store.
 */
import { readdirSync, readFileSync } from 'node:fs'
import { basename, join } from 'node:path'
import { expect, it } from 'vitest'

it('only caches live in localStorage', () => {
  const src = join(process.cwd(), 'src')
  const users = readdirSync(src, { recursive: true, encoding: 'utf8' })
    .filter((path) => /\.(ts|svelte)$/u.test(path) && !path.includes('.test.'))
    .filter((path) => readFileSync(join(src, path), 'utf8').includes('localStorage.setItem('))
    .map((path) => basename(path))
    .sort()
  expect(users).toEqual(['icon-cache.ts', 'startup-catalog.ts', 'theme-cache.ts'])
})
