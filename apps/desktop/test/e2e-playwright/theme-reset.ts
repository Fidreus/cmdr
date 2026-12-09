/**
 * Puts the theme back after every test: the house look selected, and the instance's themes
 * folder empty. A theme is app state no `ensureAppReady` touches, and it shows: a test that
 * left Retro blue selected would hand every later spec on the shard a blue window, and a theme
 * file left in the folder would show up in the next theme spec's dropdown. `fixtures.ts` runs
 * this after each test, before the leak guard.
 *
 * Order matters: switch to the house look FIRST, then empty the folder. Deleting the selected
 * file while it's still selected is a mid-session "file gone", which raises the theme toast.
 */

import fs from 'fs'
import path from 'path'
import { expect } from '@playwright/test'
import { ensureMcpClient, mcpCall } from '../e2e-shared/mcp-client.js'
import type { EvaluatablePage } from './app-death.js'
import type { PageLike } from './helpers/core.js'
import { waitBudget } from './wait-budget.js'

/** The theme Rust serves right now (`get_active_theme`'s `selection`), or `null` when it can't be read. */
const READ_SELECTION = `window.__TAURI_INTERNALS__.invoke('get_active_theme').then(function (theme) {
  return theme.selection;
}, function () { return null; })`

/** The instance's themes folder (`<CMDR_DATA_DIR>/themes`), or `null` outside an isolated instance. */
export function themesFolder(): string | null {
  const dataDir = process.env.CMDR_DATA_DIR
  return dataDir ? path.join(dataDir, 'themes') : null
}

/** Selects the house look (when it isn't already) and waits until Rust and the main window both say so. */
export async function selectHouseTheme(page: EvaluatablePage & PageLike): Promise<void> {
  // A non-string answer is an eval channel that couldn't await the invoke; `data-theme` still tells.
  const selection = await page.evaluate<unknown>(READ_SELECTION)
  const painted = await page.evaluate<boolean>(`document.documentElement.hasAttribute('data-theme')`)
  if (!painted && (typeof selection !== 'string' || selection === 'cmdr')) return
  await ensureMcpClient(page)
  await mcpCall('set_setting', { id: 'theme.active', value: 'cmdr' })
  await expect
    .poll(
      async () => {
        const now = await page.evaluate<unknown>(READ_SELECTION)
        const house = typeof now !== 'string' || now === 'cmdr'
        return house && (await page.evaluate<boolean>(`!document.documentElement.hasAttribute('data-theme')`))
      },
      { timeout: waitBudget(5000) },
    )
    .toBe(true)
}

/** The house look, and an empty themes folder. Best-effort: a dead app has a louder failure of its own. */
export async function resetThemeState(page: EvaluatablePage & PageLike): Promise<void> {
  try {
    await selectHouseTheme(page)
  } catch {
    // The app may be gone; the dead-app check reports that.
  }
  const folder = themesFolder()
  if (folder === null || !fs.existsSync(folder)) return
  for (const name of fs.readdirSync(folder)) fs.rmSync(path.join(folder, name), { recursive: true, force: true })
}
