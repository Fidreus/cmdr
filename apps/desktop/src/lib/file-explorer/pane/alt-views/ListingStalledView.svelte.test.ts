/**
 * The screen a pane shows while its folder's server or drive isn't answering. It's
 * the only thing between the user and a spinner they'd read as "this folder is
 * empty", so it has to say what's happening and offer both ways forward.
 */

import { describe, it, expect, vi } from 'vitest'
import { mount, tick } from 'svelte'
import ListingStalledView from './ListingStalledView.svelte'
import type { CloudDownload, StalledOn } from '#lib/ipc/bindings.js'
import { formatByteSize } from '#lib/units/index.js'

function mountView(stalledOn: StalledOn = 'server', cloudDownload: CloudDownload | null = null) {
  const onRetry = vi.fn()
  const onGoBack = vi.fn()
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(ListingStalledView, {
    target,
    props: { folderPath: '/Volumes/nas/photos', stalledOn, cloudDownload, onRetry, onGoBack },
  })
  return { target, onRetry, onGoBack }
}

async function detailFor(stalledOn: StalledOn): Promise<string | null | undefined> {
  const { target } = mountView(stalledOn)
  await tick()
  return target.querySelector('.detail')?.textContent
}

function button(target: HTMLElement, label: string): HTMLButtonElement {
  const found = Array.from(target.querySelectorAll('button')).find((b) => b.textContent.includes(label))
  if (!found) throw new Error(`no "${label}" button`)
  return found
}

describe('ListingStalledView', () => {
  it('says the folder is still coming, and where', async () => {
    const { target } = mountView()
    await tick()

    expect(target.textContent).toContain('Still waiting for this folder')
    expect(target.textContent).toContain('/Volumes/nas/photos')
    expect(target.querySelector('[role="status"]')).not.toBeNull()
  })

  it('retries and goes back on request', async () => {
    const { target, onRetry, onGoBack } = mountView()
    await tick()

    button(target, 'Try again').click()
    button(target, 'Go back').click()

    expect(onRetry).toHaveBeenCalledOnce()
    expect(onGoBack).toHaveBeenCalledOnce()
  })

  // The wording names what the folder waits on only when the backend proved it from the mount.
  it('names the server for a network share', async () => {
    expect(await detailFor('server')).toBe(
      'The server it’s on isn’t answering. Cmdr keeps trying in the background and opens the folder as soon as it answers.',
    )
  })

  it('names the drive for a local disk', async () => {
    expect(await detailFor('drive')).toBe(
      'The drive it’s on isn’t answering. Cmdr keeps trying in the background and opens the folder as soon as it answers.',
    )
  })

  it('keeps the combined line when the mount could be either', async () => {
    expect(await detailFor('unknown')).toBe(
      'The server or drive it’s on isn’t answering. Cmdr keeps trying in the background and opens the folder as soon as it answers.',
    )
  })

  // getcmdr/cmdr#1934: a cloud-only zip downloads for minutes before it opens. Nothing is
  // stuck, so the screen says what downloads from whom, ❌ never that a drive isn't answering.
  it('says a cloud-only archive is downloading, naming it, its provider, and its size', async () => {
    const { target } = mountView('drive', { fileName: 'backup.zip', provider: 'OneDrive', bytes: 3_000_000_000 })
    await tick()

    expect(target.querySelector('.title')?.textContent).toBe('Downloading backup.zip from OneDrive')
    expect(target.querySelector('.detail')?.textContent).toBe(
      `It’s only in the cloud, so it downloads first (${formatByteSize(3_000_000_000)}). It opens as soon as it’s here, or go back and open it later.`,
    )
    button(target, 'Go back')
  })

  it('says "the cloud" when Cmdr does not know who holds the archive', async () => {
    const { target } = mountView('unknown', { fileName: 'backup.zip', provider: null, bytes: 10 })
    await tick()

    expect(target.querySelector('.title')?.textContent).toBe('Downloading backup.zip from the cloud')
  })

  // Trying again would only stack another blocked read on the downloading file.
  it('offers no Try again while the archive downloads', async () => {
    const { target } = mountView('drive', { fileName: 'backup.zip', provider: 'OneDrive', bytes: 10 })
    await tick()

    const labels = Array.from(target.querySelectorAll('button')).map((b) => b.textContent)
    expect(labels.some((label) => label.includes('Try again'))).toBe(false)
  })
})
