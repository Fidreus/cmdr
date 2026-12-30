/** What the message after a crash says, what a screen reader hears, and what its buttons do (#2670). */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import type { InterruptedJobs, OperationItems } from '#lib/ipc/bindings.js'
import { toastSpeech } from '#lib/ui/toast/toast-speech.js'

const { dismissToast, openOperationLog } = vi.hoisted(() => ({ dismissToast: vi.fn(), openOperationLog: vi.fn() }))
vi.mock('#lib/ui/toast/index.js', () => ({ dismissToast }))
vi.mock('#lib/operation-log/operation-log-trigger.svelte.js', () => ({ openOperationLog }))

import InterruptedJobsToastContent from './InterruptedJobsToastContent.svelte'

const oneFile: OperationItems = {
  count: 1,
  kinds: { files: 1, folders: 0 },
  names: ['trip.mov'],
  from: '~/Movies',
  to: 'testnas/Movies',
  zipEdit: null,
}
const threeItems: OperationItems = { ...oneFile, count: 3, kinds: null, names: [] }

function job(over: Partial<InterruptedJobs> = {}): InterruptedJobs {
  return {
    count: 1,
    operationType: 'copy',
    reverses: null,
    summary: { source: 'trip.mov', destination: 'Movies', items: oneFile },
    ...over,
  }
}

let mounted: ReturnType<typeof mount> | null = null

async function show(jobs: InterruptedJobs): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mounted = mount(InterruptedJobsToastContent, { target, props: { toastId: 'toast-1', jobs } })
  await tick()
  return target
}

function press(target: HTMLElement, label: string): void {
  const button = [...target.querySelectorAll('button')].find((b) => b.textContent.trim() === label)
  if (!button) throw new Error(`no button ${label}`)
  button.click()
}

beforeEach(() => {
  vi.clearAllMocks()
})
afterEach(() => {
  if (mounted) void unmount(mounted)
  mounted = null
  document.body.innerHTML = ''
})

describe('InterruptedJobsToastContent', () => {
  it('names one job, where it went, and what stays', async () => {
    const target = await show(job({ summary: { source: null, destination: null, items: threeItems } }))
    expect(toastSpeech(target)).toBe(
      'An operation didn’t finish last time Copying: 3 items, to testnas/Movies Whatever had already arrived is still there.',
    )
  })

  it('promises nothing about a lone file, which lands whole or not at all', async () => {
    const target = await show(job())
    expect(toastSpeech(target)).toBe('An operation didn’t finish last time Copying: trip.mov, to testnas/Movies')
  })

  it('counts several and names the newest', async () => {
    const target = await show(job({ count: 1234 }))
    const text = toastSpeech(target)
    expect(text).toContain('1,234 operations didn’t finish last time')
    expect(text).toContain('The newest one: Copying: trip.mov')
  })

  it('promises that things stay only where they arrive one by one', async () => {
    const cases: [InterruptedJobs, boolean][] = [
      [job(), false],
      [job({ summary: { source: null, destination: null, items: threeItems } }), true],
      // A lone folder's files land one by one, and one item of an unknown kind may be a folder.
      [
        job({ summary: { source: null, destination: null, items: { ...oneFile, kinds: { files: 0, folders: 1 } } } }),
        true,
      ],
      [job({ summary: { source: null, destination: null, items: { ...oneFile, kinds: null } } }), true],
      // A move to another drive on this computer gathers everything in a hidden folder first.
      [job({ operationType: 'move' }), false],
      [job({ operationType: 'sync', summary: { source: 'Photos', destination: 'Backup', items: null } }), true],
      [
        job({ operationType: 'delete', summary: { source: null, destination: null, items: { ...oneFile, to: null } } }),
        false,
      ],
      [job({ operationType: 'compress' }), false],
      [job({ summary: { source: null, destination: null, items: { ...oneFile, zipEdit: 'copy' } } }), false],
      [job({ reverses: 'copy' }), false],
    ]
    for (const [jobs, stays] of cases) {
      const target = await show(jobs)
      expect(toastSpeech(target).includes('still there'), JSON.stringify(jobs)).toBe(stays)
    }
  })

  it('words an undo as an undo, and a synchronize run by its two sides', async () => {
    const undo = await show(job({ reverses: 'move' }))
    expect(toastSpeech(undo)).toContain('Putting files back: trip.mov')
    const sync = job({
      operationType: 'sync',
      summary: { source: '~/Photos', destination: 'Backup/Photos', items: null },
    })
    expect(toastSpeech(await show(sync))).toContain('Synchronizing: ~/Photos, to Backup/Photos')
  })

  it('opens the operation log and goes, or only goes', async () => {
    const target = await show(job())
    press(target, 'Dismiss')
    expect(openOperationLog).not.toHaveBeenCalled()
    expect(dismissToast).toHaveBeenLastCalledWith('toast-1')
    press(target, 'Open operation log')
    expect(openOperationLog).toHaveBeenCalledOnce()
    expect(dismissToast).toHaveBeenCalledTimes(2)
  })
})
