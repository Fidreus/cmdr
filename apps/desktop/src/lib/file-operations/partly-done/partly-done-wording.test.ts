import { describe, expect, it } from 'vitest'
import type { NotTransferredReason } from '#lib/ipc/bindings.js'
import {
  factsOfEvent,
  factsOfRow,
  leftBehindSoFar,
  partlyDoneSentences,
  partlyDoneTitle,
  reasonHint,
  reasonLogHint,
  reasonsInShort,
  tallyLines,
  type TallyDetails,
  type PartlyDoneFacts,
  type Took,
} from './partly-done-wording'
import messages from '#lib/intl/messages/en/fileOperations.json'
import { completed, FOUR, keptRow, tally } from './test-left-behind'

const names = { source: 'photos', destination: 'backup' }
const facts = (over: Partial<PartlyDoneFacts> = {}): PartlyDoneFacts => ({
  took: 'copied',
  total: 700,
  done: 696,
  left: 4,
  inBoth: 0,
  retryOf: null,
  ...over,
})

describe('the title is the count', () => {
  it.each([
    [facts(), 'Copied 696 of 700 files'],
    [facts({ took: 'moved', total: 215, done: 212, left: 3 }), 'Moved 212 of 215 files'],
    [facts({ took: 'extracted', total: 3_000, done: 310, left: 2_690 }), 'Extracted 310 of 3,000 files'],
    [facts({ took: 'extracted', total: 3, done: 0, left: 3 }), 'None of the 3 files could be extracted'],
    [facts({ total: 3, done: 0, left: 3 }), 'None of the 3 files could be copied'],
    [facts({ total: 1, done: 0, left: 1 }), 'The file couldn’t be copied'],
    [facts({ total: 4, done: 3, left: 1, retryOf: { total: 700, done: 696 } }), '1 file still couldn’t be copied'],
    [facts({ total: 4, done: 4, left: 0, retryOf: { total: 700, done: 696 } }), 'Copied the last 4 files'],
    // One that got there meanwhile was skipped, so "the last 4" would be untrue.
    [facts({ total: 4, done: 3, left: 0, retryOf: { total: 700, done: 696 } }), 'Copied 3 of 4 files'],
  ])('%o', (given, title) => {
    expect(partlyDoneTitle(given)).toBe(title)
  })

  it('says the same off the event and off the kept row', () => {
    expect(partlyDoneTitle(factsOfEvent(completed(), null))).toBe('Copied 696 of 700 files')
    expect(factsOfRow(keptRow())).toEqual(factsOfEvent(completed(), null))
  })

  it('never counts a file whose original stayed too as moved, off the event or off the row', () => {
    const numbers = tally({ total: 12, done: 10, inBothPlaces: 1, notTransferred: 1 })
    const list = { ...FOUR, files: 1, tally: numbers }
    const row = factsOfRow(keptRow({ operationType: 'move', notTransferred: list }))
    const event = completed({ operationType: 'move', filesProcessed: 12, filesSkipped: 1, notTransferred: list })
    expect(factsOfEvent(event, null)).toEqual(row)
    expect(partlyDoneTitle(factsOfEvent(event, null))).toBe('Moved 10 of 12 files')
  })

  it('says an extract extracted, though the backend ran it as a copy', () => {
    const items = { count: 700, kinds: null, names: [], from: null, to: null, zipEdit: null, extracts: true }
    expect(factsOfRow(keptRow({ items }))?.took).toBe('extracted')
    expect(partlyDoneTitle(factsOfEvent(completed(), null, true))).toBe('Extracted 696 of 700 files')
  })

  it('has none for a row whose numbers nobody knows', () => {
    expect(factsOfRow(keptRow({ notTransferred: null }))).toBeNull()
  })
})

describe('the sentences under it', () => {
  it.each([
    [facts(), ['4 files couldn’t be copied.', 'Everything else is in “backup”.']],
    [facts({ total: 3, done: 0, left: 3 }), ['3 files couldn’t be copied.', 'Nothing was added to “backup”.']],
    [
      facts({ took: 'moved', total: 215, done: 212, left: 3 }),
      ['3 files couldn’t be moved, so they’re still in “photos”.', 'The other 212 are now only in “backup”.'],
    ],
    [
      facts({ total: 4, done: 3, left: 1, retryOf: { total: 700, done: 696 } }),
      ['Retry copied 3 of 4 files.', '699 of 700 files are now in “backup”.'],
    ],
    [facts({ total: 4, done: 4, left: 0, retryOf: { total: 700, done: 696 } }), ['All 700 files are now in “backup”.']],
  ])('%o', (given, sentences) => {
    expect(partlyDoneSentences(given, names)).toEqual(sentences)
  })
})

it('names the one reason in short, or says how many there are', () => {
  expect(reasonsInShort([])).toBeNull()
  expect(reasonsInShort([{ reason: 'permissionDenied' }])).toBe('No permission')
  expect(reasonsInShort([{ reason: 'permissionDenied' }, { reason: 'inUse' }])).toBe('2 different reasons')
})

it('never sends anybody from the operation log to a Retry it doesn’t have', () => {
  const reasons = Object.keys(enPartlyDone())
  expect(reasons).toHaveLength(17)
  for (const reason of reasons as NotTransferredReason[]) {
    expect(reasonLogHint(reason)).not.toMatch(/retry/i)
    expect(reasonLogHint(reason)).not.toBe('')
  }
  expect(reasonHint('permissionDenied')).toContain('then retry')
  expect(reasonLogHint('permissionDenied')).toBe('Check that you have access here and at the destination.')
})

/** Every reason, by its label's key. */
function enPartlyDone(): Record<string, string> {
  const prefix = 'fileOperations.partlyDone.reason.'
  const labels = Object.entries(messages as Record<string, unknown>).filter(([key]) => key.startsWith(prefix))
  return Object.fromEntries(labels.map(([key, label]) => [key.slice(prefix.length), String(label)]))
}

it('says nothing while a running job has all its files', () => {
  expect(leftBehindSoFar('copied', 0)).toBeNull()
  expect(leftBehindSoFar('copied', 1)).toContain('1 file couldn’t be copied')
  expect(leftBehindSoFar('extracted', 1)).toContain('1 file couldn’t be extracted')
})

describe('the numbers of a stopped job', () => {
  it('has a line for each outcome that has files, and they add up to the job', () => {
    const stopped = tally({
      total: 3_400,
      done: 1_136,
      inBothPlaces: 64,
      notTransferred: 2,
      notSure: 3,
      skipped: 5,
      notReached: 2_190,
    })
    const lines = tallyLines(stopped, 'moved', names) ?? []
    expect(lines.map(({ id }) => id)).toEqual([
      'done',
      'inBothPlaces',
      'notSure',
      'notTransferred',
      'skipped',
      'notReached',
    ])
    expect(lines.reduce((sum, { count }) => sum + count, 0)).toBe(3_400)
  })

  it('tells what the job before it had brought from what was skipped', () => {
    const lines = tallyLines(tally({ total: 700, done: 100, broughtBefore: 590, skipped: 6 }), 'copied', names) ?? []
    const counted = lines.map(({ id, count }) => [id, count])
    expect(counted).toContainEqual(['broughtBefore', 590])
    expect(counted).toContainEqual(['skipped', 6])
  })

  it('counts what an earlier move brought among the files in both places, since their originals stand', () => {
    const stopped = tally({ total: 61, done: 0, notTransferred: 0, inBothPlaces: 31, broughtBefore: 29, notReached: 1 })
    const lines = tallyLines(stopped, 'moved', names, { finishesBoth: true }) ?? []
    expect(lines.map(({ id, count }) => [id, count])).toEqual([
      ['inBothPlaces', 60],
      ['notReached', 1],
    ])
  })

  const keysOf = (list: TallyDetails['list'], took: Took = 'copied') => {
    const numbers = tally({ total: 9, done: 5, notTransferred: 2, notSure: 1, notReached: 1 })
    return (tallyLines(numbers, took, names, { list }) ?? []).map(({ key }) => key.split('.').at(-1))
  }
  const reasons = (...kinds: NotTransferredReason[]) => kinds.map((reason) => ({ reason, files: 1 }))
  const inDoubt = (...folders: boolean[]) =>
    folders.map((isFolder, at) => {
      return { path: `/a/${String(at)}`, isFolder, place: `/b/${String(at)}`, onThisComputer: false }
    })

  it('says “each for a reason of its own” only when the reasons differ', () => {
    expect(keysOf({ reasons: reasons('permissionDenied'), notSure: [] })).toContain('tallyLeftCopiedOneReason')
    expect(keysOf({ reasons: reasons('permissionDenied', 'inUse'), notSure: [] })).toContain('tallyLeftCopied')
    expect(keysOf({ reasons: reasons('inUse'), notSure: [] }, 'moved')).toContain('tallyLeftMovedOneReason')
    expect(keysOf({ reasons: reasons('inUse', 'locked'), notSure: [] }, 'moved')).toContain('tallyLeftMoved')
    // Until the queue has the job's row, nobody knows the reasons.
    expect(keysOf(null)).toContain('tallyLeftCopiedOneReason')
  })

  it('has an extract’s own words on every line that names what was done', () => {
    const keys = keysOf({ reasons: reasons('inUse', 'locked'), notSure: [] }, 'extracted')
    expect(keys).toEqual(expect.arrayContaining(['tallyExtracted', 'tallyLeftExtracted', 'tallyNotReachedExtracted']))
    expect(keys.filter((key) => key?.endsWith('Copied'))).toEqual([])
  })

  it('says nothing was on its way when only a folder’s rename is in doubt', () => {
    expect(keysOf({ reasons: [], notSure: inDoubt(true) }, 'moved')).toContain('tallyNotSureFolder')
    expect(keysOf({ reasons: [], notSure: inDoubt(true, false) }, 'moved')).toContain('tallyNotSure')
    expect(keysOf({ reasons: [], notSure: inDoubt(false) })).toContain('tallyNotSure')
  })

  it('blames no connection where a disk of this computer is in doubt', () => {
    const here = (isFolder: boolean) => inDoubt(isFolder).map((item) => ({ ...item, onThisComputer: true }))
    expect(keysOf({ reasons: [], notSure: here(false) })).toContain('tallyNotSureHere')
    expect(keysOf({ reasons: [], notSure: here(true) }, 'moved')).toContain('tallyNotSureFolderHere')
    // Before the queue has the row, nobody knows which: a server is the usual one.
    expect(keysOf(null)).toContain('tallyNotSure')
  })

  it('has none for a job that stopped before it did anything', () => {
    expect(tallyLines(tally({ total: 9, done: 0, notTransferred: 0, notReached: 9 }), 'copied', names)).toBeNull()
    expect(tallyLines(null, 'copied', names)).toBeNull()
  })
})
