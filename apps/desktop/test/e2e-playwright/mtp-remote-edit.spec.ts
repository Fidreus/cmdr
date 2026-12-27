/**
 * E2E for editing a phone's file in the person's own app (#2577), over MTP: F4 in a pane, saves by "the editor" (this
 * spec, writing to the working copy), and what the phone holds after, read from the virtual device's backing folder.
 *
 * What the cable does at each step of a save is Rust's
 * (`src-tauri/src/operations_host/backend_suites/mtp_save_back_test.rs`).
 *
 * A card that takes no writes: `mtp-refusals.spec.ts`.
 *
 * Requires the app to be built with `--features playwright-e2e,virtual-mtp`.
 */

import fs from 'fs'
import path from 'path'

import { test, expect } from './fixtures.js'
import { waitBudget } from './wait-budget.js'
import { MTP_FIXTURE_ROOT } from '../e2e-shared/mtp-fixtures.js'
import { getMtpVolumePath, mcpAwaitItem, mcpNavToPath, mcpOpenMtpStorageRoot } from '../e2e-shared/mcp-client.js'
import { drainOperations, ensureAppReady } from './helpers.js'
import { INTERNAL_STORAGE, installMtpSpecSetup } from './mtp-helpers.js'
import { answerConflict, edit, saveByRename, stopEditing, untilChipSays } from './remote-edit-helpers.js'

installMtpSpecSetup()

const DOCUMENTS = path.join(MTP_FIXTURE_ROOT, 'internal', 'Documents')
const onPhone = (name: string): string => fs.readFileSync(path.join(DOCUMENTS, name), 'utf-8')

async function phoneHolds(name: string, content: string): Promise<void> {
  const read = (): string | null => (fs.existsSync(path.join(DOCUMENTS, name)) ? onPhone(name) : null)
  await expect.poll(read, { timeout: waitBudget(20_000), message: `${name} on the phone` }).toBe(content)
}

test.describe('MTP: editing a phone’s files in another app', () => {
  test.describe.configure({ timeout: waitBudget(90_000) })

  test.afterEach(async ({ tauriPage }) => {
    await stopEditing(tauriPage)
    await drainOperations(tauriPage)
  })

  test('each save lands whole on the phone, and one made there meanwhile is a question', async ({ tauriPage }) => {
    await ensureAppReady(tauriPage)
    const phone = await getMtpVolumePath(INTERNAL_STORAGE)
    await mcpOpenMtpStorageRoot('left', INTERNAL_STORAGE)
    await mcpAwaitItem('left', 'Documents')
    await mcpNavToPath('left', `${phone}/Documents`)
    await mcpAwaitItem('left', 'report.txt')
    const others = fs.readdirSync(DOCUMENTS).filter((name) => name !== 'report.txt')

    const copy = await edit(tauriPage, 'report.txt')
    expect(fs.readFileSync(copy, 'utf-8')).toBe(onPhone('report.txt'))
    await untilChipSays(tauriPage, 'Editing 1 file')
    fs.writeFileSync(copy, 'saved in place\n')
    await phoneHolds('report.txt', 'saved in place\n')
    saveByRename(copy, 'saved by rename\n')
    await phoneHolds('report.txt', 'saved by rename\n')
    await untilChipSays(tauriPage, 'Editing 1 file')
    expect(fs.readdirSync(DOCUMENTS).sort(), 'nothing of ours stays beside it').toEqual(
      [...others, 'report.txt'].sort(),
    )

    fs.writeFileSync(path.join(DOCUMENTS, 'report.txt'), 'typed on the phone, meanwhile\n')
    fs.writeFileSync(copy, 'mine\n')
    await answerConflict(tauriPage, 'saveMineAsCopy')
    await phoneHolds('report (my edit).txt', 'mine\n')
    expect(onPhone('report.txt')).toBe('typed on the phone, meanwhile\n')
  })
})
