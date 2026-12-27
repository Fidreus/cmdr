/**
 * E2E for editing a file on an SMB share that has no system mount (#2577): F4 in a pane, saves by "the editor" (this
 * spec, writing to the working copy), and what the share holds after, read with `smbclient`.
 *
 * "Keep SMB shares inside Cmdr only" is on, and the app dials the fixture through a proxy of this spec's own: its port
 * makes it a server nothing has mounted, and cutting it is what takes the share away.
 *
 * **Linux Docker lane only**, like `smb.spec.ts`: `smbclient` isn't on macOS.
 */

import fs from 'fs'
import os from 'os'
import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { startCuttableProxy, type CuttableProxy } from '../e2e-shared/cuttable-proxy.js'
import {
  setupSmb,
  teardownSmb,
  smbGuestCommands,
  smbWriteFile,
  SMB_E2E_SUITE_DIR,
  SMB_GUEST_HOST,
  SMB_GUEST_PORT,
  SMB_GUEST_SHARE,
} from '../e2e-shared/smb-fixtures.js'
import { ensureMcpClient, mcpCall, mcpNavToPath, mcpReadResource, mcpSelectVolume } from '../e2e-shared/mcp-client.js'
import { drainOperations, ensureAppReady } from './helpers.js'
import type { PageLike } from './server-ops-helpers.js'
import { answerConflict, edit, saveByRename, stopEditing, untilChipSays } from './remote-edit-helpers.js'

const FILE = 'remote-edit-site.conf'
const COPY = 'remote-edit-site (my edit).conf'
const ORIGINAL = 'listen 80;\n'
const SERVER = 'SMB Remote Edit Test'

// oxlint-disable-next-line typescript/unbound-method -- conditional skip
const describeSmb = process.platform === 'darwin' ? test.describe.skip : test.describe

const at = (name: string): string => `${SMB_E2E_SUITE_DIR}/${name}`

function put(name: string, content: string): void {
  smbWriteFile(SMB_GUEST_HOST, SMB_GUEST_PORT, SMB_GUEST_SHARE, at(name), content)
}

function onShare(name: string): string {
  try {
    return smbGuestCommands(`get "${at(name)}" -`)
  } catch {
    return '' // not there
  }
}

function remove(name: string): void {
  try {
    smbGuestCommands(`del "${at(name)}"`)
  } catch {
    // Not there: nothing to remove.
  }
}

async function shareHolds(name: string, content: string, timeout = waitBudget(20_000)): Promise<void> {
  // `smbclient` may add lines of its own around the file.
  const read = (): string => onShare(name)
  await expect.poll(read, { timeout, message: `${name} on the share` }).toContain(content)
}

/** The share's row, once the app says what its volume can do. */
async function shareRow(tauriPage: PageLike, root: string): Promise<string | null> {
  const listed = await tauriPage.evaluate<{
    data: { id: string; path: string; capabilities: { opensByWorkingCopy: boolean } | null }[]
  }>(`window.__TAURI_INTERNALS__.invoke('list_volumes')`)
  const row = listed.data.find((volume) => volume.path === root)
  return row?.capabilities?.opensByWorkingCopy === true ? row.id : null
}

describeSmb('SMB: editing files on a share with no mount in another app', () => {
  test.describe.configure({ timeout: waitBudget(150_000) })

  let proxy: CuttableProxy
  let hostId: string | undefined
  let volumeId: string | null = null

  test.beforeAll(async () => {
    setupSmb()
    proxy = await startCuttableProxy(SMB_GUEST_HOST, SMB_GUEST_PORT)
  })

  test.afterAll(async () => {
    remove(FILE)
    remove(COPY)
    await proxy.close()
    teardownSmb()
  })

  test.beforeEach(async ({ tauriPage }) => {
    remove(COPY)
    put(FILE, ORIGINAL)
    await ensureAppReady(tauriPage)
    await ensureMcpClient(tauriPage)
    await mcpCall('set_setting', { id: 'network.smbInAppOnly', value: true })
    const added = await tauriPage.evaluate<{ host: { id: string } }>(
      `window.__TAURI_INTERNALS__.invoke('connect_to_server', ${JSON.stringify({
        address: `smb://127.0.0.1:${String(proxy.port)}`,
        name: SERVER,
        username: null,
        checkReachability: true,
      })})`,
    )
    hostId = added.host.id
    await mcpSelectVolume('left', 'Servers')
    for (const [row, next] of [
      [SERVER, SMB_GUEST_SHARE],
      [SMB_GUEST_SHARE, SMB_E2E_SUITE_DIR],
    ]) {
      await mcpCall('move_cursor', { pane: 'left', filename: row })
      await mcpCall('open_under_cursor', {})
      await mcpCall('await', { pane: 'left', condition: 'has_item', value: next, timeoutSeconds: 30 })
    }
    const root = `smb-in-app://127.0.0.1:${String(proxy.port)}/${SMB_GUEST_SHARE}`
    expect(await mcpReadResource('cmdr://state'), 'no system mount was made').toContain(root)
    await expect
      .poll(async () => (volumeId = await shareRow(tauriPage, root)), { timeout: waitBudget(10_000) })
      .not.toBeNull()
    await mcpNavToPath('left', `${root}/${SMB_E2E_SUITE_DIR}`)
    await mcpCall('await', { pane: 'left', condition: 'has_item', value: FILE, timeoutSeconds: 30 })
  })

  test.afterEach(async ({ tauriPage }) => {
    proxy.restore()
    await stopEditing(tauriPage)
    await drainOperations(tauriPage)
    await mcpSelectVolume('left', os.platform() === 'linux' ? 'Root' : 'Macintosh HD').catch(() => {})
    // Forgetting a server leaves its share connected, and the next test connects from the start.
    if (volumeId !== null) await mcpCall('eject', { volumeId }).catch(() => {})
    await mcpCall('set_setting', { id: 'network.smbInAppOnly', value: false }).catch(() => {})
    if (hostId !== undefined) {
      await tauriPage
        .evaluate(`window.__TAURI_INTERNALS__.invoke('forget_saved_smb_host', { id: ${JSON.stringify(hostId)} })`)
        .catch(() => {})
    }
  })

  test('each save reaches the share, and a change there is a question', async ({ tauriPage }) => {
    const copy = await edit(tauriPage, FILE)
    expect(fs.readFileSync(copy, 'utf-8')).toBe(ORIGINAL)
    await untilChipSays(tauriPage, 'Editing 1 file')
    fs.writeFileSync(copy, 'saved in place\n')
    await shareHolds(FILE, 'saved in place\n')
    saveByRename(copy, 'saved by rename\n')
    await shareHolds(FILE, 'saved by rename\n')
    await untilChipSays(tauriPage, 'Editing 1 file')

    put(FILE, 'theirs, meanwhile\n')
    fs.writeFileSync(copy, 'mine\n')
    await answerConflict(tauriPage, 'saveMineAsCopy')
    await shareHolds(COPY, 'mine\n')
    expect(onShare(FILE)).toContain('theirs, meanwhile\n')
  })

  test('a save made while the share is away goes up by itself once it’s back', async ({ tauriPage }) => {
    const copy = await edit(tauriPage, FILE)
    proxy.cut()
    fs.writeFileSync(copy, 'saved offline\n')
    await untilChipSays(tauriPage, 'Waiting to save back')
    expect(onShare(FILE)).toContain(ORIGINAL)
    proxy.restore()
    await shareHolds(FILE, 'saved offline\n', waitBudget(60_000))
    await untilChipSays(tauriPage, 'Editing 1 file')
  })
})
