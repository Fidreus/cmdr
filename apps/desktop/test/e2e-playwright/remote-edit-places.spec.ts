/**
 * E2E for editing a file in the person's own app on the servers beside SFTP: WebDAV, NFS, and S3
 * (#2577). One story each: F4 opens a copy, a save reaches the server with what the file wears kept,
 * and somebody else's version is a question before it's replaced; and one for a file inside a zip
 * there. Everything the places share (Enter,
 * undo, outages, quitting) is `remote-edit-sftp.spec.ts`'s; what each server does at every step is in
 * the write engine's `*_save_back_test.rs`.
 *
 * The server is added over IPC: the sheet is `server-ops-*.spec.ts`'s subject. What the server holds
 * is read through each fixture's side door (`../e2e-shared/place-fixtures.ts`). NFS and S3 are on the
 * Linux lane's networks alone.
 */

import fs from 'fs'
import path from 'path'
import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { restoreFixtureTree } from '../e2e-shared/fixture-manifest.js'
import { initMcpClient, mcpCall } from '../e2e-shared/mcp-client.js'
import { nfsPlace, s3Place, webdavPlace, type PlaceFixture } from '../e2e-shared/place-fixtures.js'
import { uniqueScratchDir } from '../e2e-shared/server-fixtures.js'
import { dismissAllToasts, drainOperations, ensureAppReady, getFixtureRoot, pointerClick } from './helpers.js'
import { answerConflict, edit, stopEditing, untilChipSays } from './remote-edit-helpers.js'
import { focusSide, openSwitcher, paneLists, paneLocation, switcherRow, type PageLike } from './server-ops-helpers.js'
import { buildZip, readZip } from './zip-files.js'

const ORIGINAL = 'listen 80;\n'
const FILE = 'site.conf'
const ZIP = 'site.zip'
const INSIDE = 'inside.conf'

/** Forgets every saved server at `authority`, and with it the volume. */
async function forgetPlace(tauriPage: PageLike, authority: string): Promise<void> {
  await tauriPage.evaluate(`(async function () {
    var invoke = window.__TAURI_INTERNALS__.invoke;
    for (var server of await invoke('list_saved_servers')) {
      if (server.places.some(function (place) { return place.appRoot.includes(${JSON.stringify(authority)}); })) {
        await invoke('forget_server', { id: server.id });
      }
    }
  })()`)
}

/** Connects to the place, and answers with its volume and its root's app path. */
async function connect(tauriPage: PageLike, place: PlaceFixture): Promise<{ volumeId: string; appRoot: string }> {
  const args = { ...place.connect, attemptId: `e2e-${place.label}`, ssh: null }
  const outcome = await tauriPage.evaluate<{ outcome: string; volumeId?: string }>(
    `window.__TAURI_INTERNALS__.invoke('connect_server', ${JSON.stringify(args)})`,
  )
  expect(outcome.outcome).toBe('connected')
  const servers = await tauriPage.evaluate<{ places: { volumeId: string; appRoot: string }[] }[]>(
    `window.__TAURI_INTERNALS__.invoke('list_saved_servers')`,
  )
  const saved = servers.flatMap((server) => server.places).find((each) => each.volumeId === outcome.volumeId)
  if (!saved) throw new Error(`the app saved no ${place.label} place`)
  return saved
}

const PLACES: [string, () => PlaceFixture | null][] = [
  ['WebDAV', webdavPlace],
  ['NFS', nfsPlace],
  ['S3', s3Place],
]

test.describe.configure({ timeout: waitBudget(120_000) })

for (const [label, open] of PLACES) {
  const place = open()

  test.describe(`Editing files on ${label} in another app`, () => {
    test.skip(place === null, 'its fixture is on the Linux lane’s Docker network only')
    // Narrowed for TypeScript; a skipped describe never gets here.
    if (place === null) return
    const dir = uniqueScratchDir(label.toLowerCase())
    const at = (name: string): string => `${dir}/${name}`
    const onServer = (name: string): string | null => place.readFile(at(name))?.toString('utf-8') ?? null
    const serverHolds = async (name: string, content: string): Promise<void> => {
      await expect.poll(() => onServer(name), { timeout: waitBudget(20_000), message: name }).toBe(content)
    }

    test.beforeEach(async ({ tauriPage }) => {
      place.mkdir(dir)
      place.writeFile(at(FILE), ORIGINAL)
      await initMcpClient(tauriPage)
      await ensureAppReady(tauriPage)
      await forgetPlace(tauriPage, place.authority)
      const { volumeId, appRoot } = await connect(tauriPage, place)
      await openSwitcher(tauriPage, 'left')
      await expect.poll(() => tauriPage.isVisible(switcherRow(volumeId)), { timeout: waitBudget(5000) }).toBeTruthy()
      expect(await pointerClick(tauriPage, `document.querySelector('${switcherRow(volumeId)}')`)).toBe('clicked')
      await expect
        .poll(async () => (await paneLocation('left')).volumeId, { timeout: waitBudget(15_000) })
        .toBe(volumeId)
      await mcpCall('nav_to_path', { pane: 'left', path: `${appRoot.replace(/\/$/, '')}/${dir}` })
      await expect.poll(() => paneLists(tauriPage, 'left', FILE), { timeout: waitBudget(15_000) }).toBeTruthy()
      await focusSide(tauriPage, 'left')
    })

    test.afterEach(async ({ tauriPage }) => {
      await stopEditing(tauriPage)
      await drainOperations(tauriPage)
      await dismissAllToasts(tauriPage)
      await ensureAppReady(tauriPage)
      await forgetPlace(tauriPage, place.authority)
      place.remove(dir)
      restoreFixtureTree(getFixtureRoot())
    })

    test('a save goes back with what the file wears, and never over somebody else’s version unasked', async ({
      tauriPage,
    }) => {
      const worn = place.wears(at(FILE))
      const copy = await edit(tauriPage, FILE)
      expect(path.basename(copy)).toBe(FILE)
      expect(fs.readFileSync(copy, 'utf-8')).toBe(ORIGINAL)

      fs.writeFileSync(copy, 'listen 81;\n')
      await serverHolds(FILE, 'listen 81;\n')
      await untilChipSays(tauriPage, 'Editing 1 file')
      expect(place.wears(at(FILE))).toBe(worn)
      expect(place.list(dir)).toEqual([FILE])

      // As long as ours, right behind it.
      place.writeFile(at(FILE), 'listen 82;\n')
      fs.writeFileSync(copy, 'listen 83;\n')
      await untilChipSays(tauriPage, 'Changed elsewhere')
      expect(onServer(FILE)).toBe('listen 82;\n')
      await answerConflict(tauriPage, 'replaceServers')
      await serverHolds(FILE, 'listen 83;\n')
      expect(place.wears(at(FILE))).toBe(worn)
      expect(place.list(dir)).toEqual([FILE])
    })

    test('a file inside a zip takes a save, and the zip keeps what it wears', async ({ tauriPage }) => {
      const files = { [INSIDE]: ORIGINAL, 'readme.txt': 'about this site\n' }
      place.writeFile(at(ZIP), buildZip(files))
      const worn = place.wears(at(ZIP))
      const folder = (await paneLocation('left')).path
      await mcpCall('nav_to_path', { pane: 'left', path: `${folder}/${ZIP}` })
      await expect.poll(() => paneLists(tauriPage, 'left', INSIDE), { timeout: waitBudget(15_000) }).toBeTruthy()

      const copy = await edit(tauriPage, INSIDE)
      expect(fs.readFileSync(copy, 'utf-8')).toBe(ORIGINAL)
      fs.writeFileSync(copy, 'listen 81;\n')

      const inZip = (): Record<string, string> => readZip(place.readFile(at(ZIP)) ?? Buffer.alloc(0))
      await expect.poll(inZip, { timeout: waitBudget(20_000) }).toEqual({ ...files, [INSIDE]: 'listen 81;\n' })
      await untilChipSays(tauriPage, 'Editing 1 file')
      expect(place.wears(at(ZIP))).toBe(worn)
      expect(place.list(dir)).toEqual([FILE, ZIP])
    })
  })
}
