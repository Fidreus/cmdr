/**
 * A pick from the footer's "More" menu closes the card in the same flush the menu closes, the way
 * `routes/(main)/+layout.svelte` wires it: the dialog sits under `{#if aboutThisState.card}`, its `card` prop reads
 * that slot live, and `actFromCard` nulls it. The menu is portaled (Ark-style `tick().then(mount)`), so on svelte
 * 5.58.1+ its rows re-run before the `{#if}` takes the dialog down. Read bare, the slot then throws into the
 * `DialogBoundary`; read through `heldSlot`, as the layout does, it doesn't.
 * `lib/ui/DETAILS.md` § "A slot-fed dialog holds its last props".
 */

import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushSync, mount, tick, unmount } from 'svelte'
import type { AboutAction } from '#lib/ipc/bindings.js'
import type { AboutCardData } from './about-card'
import AboutThisDialog from './AboutThisDialog.svelte'
import { aboutThisFixtures } from '#lib/dialog-gallery/fixtures/about-this.js'
import Host from '../../../test/fixtures/nullable-slot-host-fixture.svelte'

vi.mock('#lib/tauri-commands/index.js', () => ({
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  copyToClipboard: vi.fn(() => Promise.resolve()),
}))

let mounted: ReturnType<typeof mount> | null = null

afterEach(() => {
  if (mounted) void unmount(mounted)
  mounted = null
  document.body.innerHTML = ''
})

/** Opens the card under a slot-fed host, picks Move to trash under "More", and says what the pick threw. */
async function pickFromMore(held: boolean): Promise<{ thrown: unknown; acted: AboutAction[] }> {
  const fixture = aboutThisFixtures.downloaded
  if (!fixture) throw new Error('no fixture')
  let card = $state.raw<AboutCardData | null>(fixture)
  const acted: AboutAction[] = []

  mounted = mount(Host, {
    target: document.body.appendChild(document.createElement('div')),
    props: {
      component: AboutThisDialog,
      held,
      slot: () => card,
      props: (current: () => AboutCardData) => ({
        get card() {
          return current()
        },
        onClose: () => {},
        onGoTo: () => {},
        onAct: (action: AboutAction) => {
          acted.push(action)
          card = null
        },
        onStopVerdict: () => {},
        aiHintDismissed: false,
        onDismissAiHint: () => {},
      }),
    },
  })
  flushSync()
  await tick()

  document.querySelector<HTMLButtonElement>('[data-action="more"] button')?.click()
  flushSync()
  await tick()
  await tick()
  const row = document.querySelector<HTMLElement>('[data-menu-row="moveToTrash"]')
  if (!row) throw new Error('the "More" menu has no Move to trash row')

  let thrown: unknown = null
  try {
    row.click()
    flushSync()
    await tick()
  } catch (error) {
    thrown = error
  }
  return { thrown, acted }
}

describe('a "More" pick that closes the card', () => {
  it('throws through a bare slot: the hazard `heldSlot` exists for', async () => {
    const { thrown } = await pickFromMore(false)
    expect(thrown).toBeInstanceOf(TypeError)
  })

  it('takes the dialog down cleanly through `heldSlot`, as the layout wires it', async () => {
    const { thrown, acted } = await pickFromMore(true)
    expect(thrown).toBeNull()
    expect(acted).toEqual([{ type: 'moveToTrash' }])
    expect(document.querySelector('[data-about-actions]')).toBeNull()
  })
})
