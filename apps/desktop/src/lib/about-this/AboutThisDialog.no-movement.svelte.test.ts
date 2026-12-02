/**
 * The card's "No movement" promise (DETAILS § Layout) for what lands after the first frame (#1203): a late answer
 * longer than its row's reservation is cut at it until the settle (and stays whole for a screen reader), and a take
 * whose answer comes after the first frame fills the place the settings reserved, so the card's width and footer
 * never change before the settle. happy-dom has no layout, so these pin the held heights and the panel's width, which
 * are what keep everything still in a real webview.
 */

import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushSync, mount, tick, unmount } from 'svelte'
import type { AboutEvent } from '#lib/ipc/bindings.js'
import AboutThisDialog from './AboutThisDialog.svelte'
import { applyAboutEvent, type AboutCardData } from './about-card'
import type { VerdictPlace } from './about-verdict'
import { aboutThisFixtures } from '#lib/dialog-gallery/fixtures/about-this.js'

vi.mock('#lib/tauri-commands/index.js', () => ({
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  copyToClipboard: vi.fn(() => Promise.resolve()),
}))
vi.mock('#lib/ai/cloud-consent.svelte.js', () => ({ openCloudConsentSettings: vi.fn() }))
vi.mock('#lib/settings/settings-window.js', () => ({ openSettingsWindow: vi.fn(() => Promise.resolve()) }))

let mounted: ReturnType<typeof mount> | null = null

afterEach(() => {
  if (mounted) void unmount(mounted)
  mounted = null
  document.body.innerHTML = ''
})

function fixture(id: string): AboutCardData {
  const card = aboutThisFixtures[id]
  if (!card) throw new Error(`no fixture ${id}`)
  return card
}

/** The download card as its first frame had it: everything but the download record in, nothing settled, no take. */
function downloadedBeforeTheRecord(): { first: AboutCardData; full: AboutCardData } {
  const full = fixture('downloaded')
  const facts = { ...full.facts }
  delete facts.download
  return { first: { ...full, facts, settled: false, verdict: null }, full }
}

function fold(card: AboutCardData, updates: AboutEvent['update'][]): AboutCardData {
  return updates.reduce((next, update) => applyAboutEvent(next, { requestId: card.requestId, update }), card)
}

/** Mounts the dialog over live props, so a test can land events after the first frame. */
async function render(card: AboutCardData, expectedTakePlace: VerdictPlace = 'none') {
  const props = $state({
    card,
    onClose: () => {},
    onGoTo: () => {},
    onAct: () => {},
    onStopVerdict: () => {},
    aiHintDismissed: false,
    onDismissAiHint: () => {},
    expectedTakePlace,
  })
  const target = document.createElement('div')
  document.body.appendChild(target)
  mounted = mount(AboutThisDialog, { target, props })
  flushSync()
  await tick()
  return {
    target,
    land: async (next: AboutCardData): Promise<void> => {
      props.card = next
      flushSync()
      await tick()
    },
  }
}

const panelWidth = (): string => {
  const panel = document.querySelector<HTMLElement>('[data-dialog-id="tell-me-about-this"] [style*="width"]')
  return panel?.style.width ?? ''
}

describe('a long answer landing after the first frame', () => {
  it('is cut at its row’s reservation until the facts settle, so no row below it moves', async () => {
    const { first, full } = downloadedBeforeTheRecord()
    const { target, land } = await render(first)
    const row = (): HTMLElement | null => target.querySelector('[data-row-kind="download"]')
    const heldBefore = row()?.style.minHeight
    expect(heldBefore).toBeTruthy()

    // The record lands: the host, its page, and two Copy buttons, longer than the two lines the row reserves.
    await land({ ...first, facts: { ...first.facts, download: full.facts.download } })
    const answer = row()?.querySelector('dd')
    expect(row()?.style.minHeight).toBe(heldBefore)
    expect(answer?.style.maxHeight).toBe(heldBefore)
    expect(answer?.classList.contains('held')).toBe(true)
    // Cut, never dropped: the whole answer is in the DOM for a screen reader, and its buttons are still Tab stops.
    expect(answer?.textContent).toContain('releases.tessera.example')
    expect(answer?.querySelectorAll('button:not([tabindex="-1"])').length).toBeGreaterThan(0)

    // The settle is the one release: the row takes its own height.
    await land({ ...first, facts: { ...first.facts, download: full.facts.download }, settled: true })
    expect(row()?.style.minHeight).toBe('')
    expect(row()?.querySelector('dd')?.style.maxHeight).toBe('')
    expect(row()?.querySelector('dd')?.classList.contains('held')).toBe(false)
  })
})

describe('a take answering after the first frame', () => {
  it('keeps the card’s width: AI on reserves the take’s column, waiting, from the first frame', async () => {
    const { first } = downloadedBeforeTheRecord()
    const { target, land } = await render(first, 'column')
    expect(panelWidth()).toBe('60rem')
    const column = target.querySelector('[data-take-column]')
    expect(column?.querySelector('[data-verdict="pending"]')?.textContent).toContain('Writing a short take…')

    await land(
      fold(first, [
        { type: 'verdictPlanned', trust: 'trusted' },
        { type: 'verdictDelta', text: 'A disk image from a vendor’s release page.' },
      ]),
    )
    expect(panelWidth()).toBe('60rem')
    expect(target.querySelector('[data-take-column]')?.textContent).toContain(
      'A disk image from a vendor’s release page.',
    )
  })

  it('keeps the footer: AI off reserves the hint line’s height from the first frame', async () => {
    const { first } = downloadedBeforeTheRecord()
    await render(first, 'hint')
    expect(panelWidth()).toBe('40rem')
    expect(document.querySelector('.hint-reserved')).not.toBeNull()
    // The reserved line is height only: nothing to read or reach.
    expect(document.querySelector('.hint-reserved')?.getAttribute('aria-hidden')).toBe('true')
  })

  it('holds the column the first frame drew when the gate answers a hint, and changes only at the settle', async () => {
    const { first } = downloadedBeforeTheRecord()
    const { target, land } = await render(first, 'column')
    const answered = fold(first, [{ type: 'verdictUnavailable', why: { kind: 'noCloudConsent' } }])
    await land(answered)
    expect(panelWidth()).toBe('60rem')
    expect(target.querySelector('[data-take-column="held"]')).not.toBeNull()
    expect(document.querySelector('[data-ai-hint]')).toBeNull()

    await land({ ...answered, settled: true })
    expect(panelWidth()).toBe('40rem')
    expect(target.querySelector('[data-take-column]')).toBeNull()
    expect(document.querySelector('[data-ai-hint="noCloudConsent"]')).not.toBeNull()
  })

  it('takes the answer’s layout on the first frame when it’s already in, whatever the settings guessed', async () => {
    const { first } = downloadedBeforeTheRecord()
    const answered = fold(first, [{ type: 'verdictUnavailable', why: { kind: 'turnedOff' } }])
    const { target } = await render(answered, 'column')
    expect(panelWidth()).toBe('40rem')
    expect(target.querySelector('[data-take-column]')).toBeNull()
  })
})
