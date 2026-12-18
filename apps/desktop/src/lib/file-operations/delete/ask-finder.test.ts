/**
 * When "Ask Finder to delete" shows, and when a trash may ask Finder unprompted
 * (cmdr-reports#164). macOS's one-time automation prompt must only ever follow the
 * person's own click or their "Always do this".
 */
import { describe, it, expect, onTestFinished, vi } from 'vitest'
import { withCapabilities } from '#lib/platform/test-platform.js'

// The one setting this module reads and writes, held here so a test sees its own writes.
const stored = vi.hoisted(() => new Map<string, unknown>())
vi.mock(import('#lib/settings/index.js'), async (importOriginal) => {
  const actual = await importOriginal()
  return {
    ...actual,
    getSetting: ((id: string) => stored.get(id) ?? false) as typeof actual.getSetting,
    setSetting: ((id: string, value: unknown) => stored.set(id, value)) as unknown as typeof actual.setSetting,
  }
})

import { mayAskFinderUnprompted, offersAskFinder, rememberAskFinderAnswer } from './ask-finder'
import { planCompletionToasts } from '../transfer/transfer-complete-toast'

const KEY = 'fileOperations.trashThroughFinder'

function resetSetting(): void {
  stored.clear()
}

describe('Ask Finder to delete', () => {
  it('shows only for items Finder may still take, where the OS has a Finder', () => {
    onTestFinished(withCapabilities('askFinderToTrash'))
    expect(offersAskFinder(['/cloud/a.txt'])).toBe(true)
    expect(offersAskFinder([])).toBe(false)
    expect(offersAskFinder(undefined)).toBe(false)
  })

  it('never shows where there is no Finder', () => {
    onTestFinished(withCapabilities())
    expect(offersAskFinder(['/cloud/a.txt'])).toBe(false)
  })

  it('asks Finder unprompted only once the person ticked Always do this', () => {
    onTestFinished(withCapabilities('askFinderToTrash'))
    onTestFinished(resetSetting)
    resetSetting()
    expect(mayAskFinderUnprompted()).toBe(false)

    rememberAskFinderAnswer(false)
    expect(stored.has(KEY)).toBe(false)
    expect(mayAskFinderUnprompted()).toBe(false)

    rememberAskFinderAnswer(true)
    expect(mayAskFinderUnprompted()).toBe(true)
  })

  it('still raises the toast beside a done state kept open, which has no button of its own', () => {
    onTestFinished(withCapabilities('askFinderToTrash'))
    const refusedByCloud = { itemCount: 1, reason: 'cloudDriveRefused' as const, finderMayTrash: ['/cloud/a.txt'] }
    const refusedElsewhere = { itemCount: 1, reason: 'locked' as const, finderMayTrash: [] }
    const keptOpen = { keptOpen: true, doneToasts: true }
    const input = { operationType: 'trash' as const, filesProcessed: 1, filesSkipped: 0 }

    expect(planCompletionToasts({ ...input, refused: refusedByCloud }, keptOpen).refused).not.toBeNull()
    expect(planCompletionToasts({ ...input, refused: refusedElsewhere }, keptOpen).refused).toBeNull()
  })
})
