/**
 * The style dump: what every visible piece of text looks like, on every surface we
 * can stage, and which `font-size` / `font-weight` / `color` declarations change
 * nothing anywhere (#1665).
 *
 * A measuring sweep, not a pass/fail suite, so it runs only under its own
 * `style-dump` shard kind (`playwright.config.ts`), by hand. It walks the same
 * surfaces as two lane specs, through THEIR code:
 *
 * - every `MAIN_PASS_STEPS` step in stage-only mode, as `i18n-capture-staging.spec.ts`
 *   does, measured from the staged-surface observer (`setStagedSurfaceObserver`) at
 *   the moment each surface is proven ready;
 * - every `DIALOG_GALLERY_ENTRIES` state, as `dialog-inset.spec.ts` does, through
 *   `dialog-gallery-helpers.ts`.
 *
 * Env:
 * - `CMDR_STYLE_DUMP_OUT`: the JSONL to write, one row per visible text element.
 * - `CMDR_STYLE_DUMP_REDUNDANCY`: also run the redundancy pass, writing its JSON
 *   report here. Slow: every matched declaration is removed and re-measured.
 * - `CMDR_STYLE_DUMP_REDUNDANCY_PRIOR`: an earlier sweep's redundancy report (same
 *   build) to fold in, so the verdict covers both runs (the other colour scheme).
 * - `CMDR_STYLE_DUMP_ALL_STEPS=1`: also walk the steps the lane leaves out
 *   (`notStagedInLane`), for an app launched with what they need.
 *
 * Recipe, output formats, and the rules behind each verdict: `DETAILS.md` § "The
 * style dump".
 */

import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { waitBudget } from './wait-budget.js'
import { test } from './fixtures.js'
import { drainOperations, ensureAppReady, getFixtureRoot, dismissAllToasts } from './helpers.js'
import { restoreFixtureTree } from '../e2e-shared/fixture-manifest.js'
import { recreateFixtures } from '../e2e-shared/fixtures.js'
import type { TauriPage } from '@srsholmes/tauri-playwright'
import { setStageOnly } from './i18n-capture-config.js'
import { setStagedSurfaceObserver, type StagedSurfaceSighting } from './i18n-capture-helpers.js'
import { MAIN_PASS_STEPS, type PassLedger } from './i18n-capture-main-pass.js'
import {
  closeGallerySurface,
  createFixtureDir,
  openGalleryState,
  skipWithoutGallery,
} from './dialog-gallery-helpers.js'
import { DIALOG_GALLERY_ENTRIES } from '../../src/lib/dialog-gallery/gallery-registry.js'
import {
  measureScript,
  redundancyScript,
  structuralKey,
  type RedundancyResult,
  type StyleDumpRow,
  type TextElementReading,
} from './style-dump-probe.js'
import { buildSourceIndex, type SourceIndex } from './style-dump-source.js'
import { RedundancyLedger, type LedgerSnapshot } from './style-dump-redundancy.js'

const dumpPath = process.env.CMDR_STYLE_DUMP_OUT ?? ''
const redundancyPath = process.env.CMDR_STYLE_DUMP_REDUNDANCY ?? ''
const redundancyPriorPath = process.env.CMDR_STYLE_DUMP_REDUNDANCY_PRIOR ?? ''
const desktopDir = join(dirname(fileURLToPath(import.meta.url)), '..', '..')

let sourceIndex: SourceIndex | null = null
const ledger = new RedundancyLedger()
const sweep = { surfaces: 0, rows: 0, failed: [] as string[], unmappedHashes: new Set<string>() }

async function measureSurface(page: TauriPage, surface: string, windowLabel: string): Promise<void> {
  const index = sourceIndex
  if (index === null) return
  try {
    const readings = await page.evaluate<TextElementReading[]>(measureScript())
    const rows = readings.map((reading): StyleDumpRow => {
      const component = index.hashToFile.get(reading.svelteHash) ?? ''
      if (reading.svelteHash !== '' && component === '') sweep.unmappedHashes.add(reading.svelteHash)
      return { surface, window: windowLabel, key: structuralKey(reading.path, reading.text), component, ...reading }
    })
    if (rows.length > 0) appendFileSync(dumpPath, rows.map((row) => JSON.stringify(row)).join('\n') + '\n')
    sweep.surfaces++
    sweep.rows += rows.length
    if (redundancyPath !== '') {
      const result = await page.evaluate<RedundancyResult>(redundancyScript({ skip: ledger.changedIds() }))
      ledger.add(`${surface}@${windowLabel}`, result.declarations, result.restoreFailures)
      const tested = result.declarations.filter((d) => d.tested).length
      console.log(
        `[style-dump] ${surface}@${windowLabel}: ${String(rows.length)} rows, ${String(tested)} declarations tested in ${String(result.millis)} ms`,
      )
    } else {
      console.log(`[style-dump] ${surface}@${windowLabel}: ${String(rows.length)} rows`)
    }
  } catch (err) {
    sweep.failed.push(`${surface}@${windowLabel}: measuring threw: ${err instanceof Error ? err.message : String(err)}`)
  }
}

async function observe(sighting: StagedSurfaceSighting): Promise<void> {
  await measureSurface(sighting.page, sighting.label, sighting.windowLabel)
}

test.describe('Style dump', () => {
  test.skip(dumpPath === '', 'set CMDR_STYLE_DUMP_OUT to run the style dump (DETAILS.md § "The style dump")')
  // The staging it reuses branches on macOS (see `i18n-capture-staging.spec.ts`).
  test.skip(process.platform !== 'darwin', 'the capture staging this walks runs on macOS only')

  test.beforeAll(() => {
    mkdirSync(dirname(dumpPath), { recursive: true })
    writeFileSync(dumpPath, '')
    sourceIndex = buildSourceIndex(desktopDir)
    if (redundancyPriorPath !== '') {
      const prior = JSON.parse(readFileSync(redundancyPriorPath, 'utf8')) as { ledger: LedgerSnapshot }
      ledger.load(prior.ledger, 'prior')
    }
    setStageOnly(true)
    setStagedSurfaceObserver(observe)
  })

  test.afterAll(() => {
    setStagedSurfaceObserver(null)
    setStageOnly(false)
    console.log(
      `[style-dump] ${String(sweep.rows)} rows from ${String(sweep.surfaces)} surface sightings → ${dumpPath}`,
    )
    if (sweep.unmappedHashes.size > 0) {
      console.log(`[style-dump] svelte hashes with no component: ${[...sweep.unmappedHashes].join(', ')}`)
    }
    for (const line of sweep.failed) console.log(`[style-dump] gap: ${line}`)
    if (redundancyPath !== '' && sourceIndex !== null) {
      const report = ledger.report(sourceIndex)
      mkdirSync(dirname(redundancyPath), { recursive: true })
      writeFileSync(redundancyPath, JSON.stringify({ notMeasured: sweep.failed, ...report }, null, 2) + '\n')
      console.log(`[style-dump] redundancy: ${JSON.stringify(report.counts)} → ${redundancyPath}`)
    }
  })

  // As in the staging spec: drain, then restore, in ONE hook.
  test.afterEach(async ({ tauriPage }) => {
    await drainOperations(tauriPage)
    restoreFixtureTree(getFixtureRoot())
  })

  for (const step of MAIN_PASS_STEPS) {
    // The gallery step is walked below, state by state, the way `dialog-inset` opens them.
    if (step.name === 'gallery-dialogs') continue
    if (step.notStagedInLane !== undefined && process.env.CMDR_STYLE_DUMP_ALL_STEPS !== '1') continue
    test(step.name, async ({ tauriPage }) => {
      test.setTimeout(waitBudget(redundancyPath === '' ? 60000 : 900000))
      const passLedger: PassLedger = { report: {}, failed: [], skipped: [] }
      await step.run(tauriPage as TauriPage, passLedger)
      for (const label of passLedger.failed) sweep.failed.push(`${label}: staging failed (step ${step.name})`)
    })
  }

  test('gallery dialogs', async ({ tauriPage }) => {
    test.setTimeout(waitBudget(redundancyPath === '' ? 300000 : 3600000))
    const page = tauriPage as TauriPage
    recreateFixtures(getFixtureRoot())
    await ensureAppReady(page)
    await skipWithoutGallery(page)
    const fixtures = await createFixtureDir(page)
    for (const entry of DIALOG_GALLERY_ENTRIES) {
      if (entry.status !== 'ready') continue
      // Same reason as `dialog-inset.spec.ts`: a real copy can't be cleanly closed by this sweep.
      if (entry.openedBy === 'real-operation') {
        sweep.failed.push(`gallery/${entry.dialogId}: skipped, opened by a real operation`)
        continue
      }
      for (const state of entry.states) {
        const surface = `gallery/${entry.dialogId}/${state.id}`
        await openGalleryState(page, entry.dialogId, state.id, fixtures)
        const opened = await page
          .waitForSelector(`[data-dialog-id="${entry.dialogId}"]`, 8000)
          .then(() => true)
          .catch(() => false)
        if (opened) await measureSurface(page, surface, 'main')
        else sweep.failed.push(`${surface}: the trigger produced no dialog within 8 s`)
        if (!(await closeGallerySurface(page, entry.dialogId))) {
          sweep.failed.push(`${surface}: measured, but still open after the sweep tried to close it`)
        }
      }
    }
    await dismissAllToasts(page).catch(() => {})
  })
})
