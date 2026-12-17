import { describe, it, expect, beforeAll, afterAll } from 'vitest'
import { _setLocaleForTests } from '#lib/intl/locale.js'
import type { AttributeSkips } from '#lib/ipc/bindings.js'
import { attributesOutcome, attributeSkipSentences } from './attributes-outcome'

beforeAll(() => {
  _setLocaleForTests('en-US')
})
afterAll(() => {
  _setLocaleForTests(null)
})

const NONE: AttributeSkips = {
  notOwner: 0,
  noAccess: 0,
  locked: 0,
  readOnlyVolume: 0,
  link: 0,
  otherDrive: 0,
  unreadable: 0,
  vanished: 0,
  notFullyApplied: 0,
  unavailable: 0,
  other: 0,
}

describe('attributeSkipSentences', () => {
  it('says nothing without skips', () => {
    expect(attributeSkipSentences(null)).toEqual([])
    expect(attributeSkipSentences(NONE)).toEqual([])
  })

  it('words each reason, singular and plural', () => {
    expect(attributeSkipSentences({ ...NONE, notOwner: 3 })).toEqual([
      'You don’t own 3 of these, so they stayed as they were.',
    ])
    expect(attributeSkipSentences({ ...NONE, notOwner: 1 })).toEqual([
      'You don’t own 1 of these, so it stayed as it was.',
    ])
    expect(attributeSkipSentences({ ...NONE, link: 2, otherDrive: 1 })).toEqual([
      'Skipped 2 links: Cmdr never changes or follows a link.',
      'Didn’t go into 1 folder that holds another drive.',
    ])
  })

  it('words every reason the engine counts', () => {
    const every = Object.fromEntries(Object.keys(NONE).map((key) => [key, 2])) as unknown as AttributeSkips
    const sentences = attributeSkipSentences(every)
    expect(sentences).toHaveLength(Object.keys(NONE).length)
    for (const sentence of sentences) expect(sentence).toMatch(/2/)
  })
})

describe('attributesOutcome', () => {
  it('counts what changed, folders included', () => {
    expect(attributesOutcome({ filesProcessed: 5, filesSkipped: 0, attributeSkips: null })).toBe(
      'Changed the attributes of 5 items.',
    )
    expect(attributesOutcome({ filesProcessed: 1, filesSkipped: 0, attributeSkips: null })).toBe(
      'Changed the attributes of 1 item.',
    )
  })

  it('names the one item when the run touched only it', () => {
    expect(attributesOutcome({ filesProcessed: 1, filesSkipped: 0, attributeSkips: null, onlyName: 'build.sh' })).toBe(
      'Changed the attributes of “build.sh”.',
    )
  })

  it('counts when the one item was a folder with more inside, or was skipped', () => {
    expect(attributesOutcome({ filesProcessed: 4, filesSkipped: 0, attributeSkips: null, onlyName: 'src' })).toBe(
      'Changed the attributes of 4 items.',
    )
    expect(
      attributesOutcome({
        filesProcessed: 1,
        filesSkipped: 1,
        attributeSkips: { ...NONE, notOwner: 1 },
        onlyName: 'x',
      }),
    ).toBe('Nothing changed. You don’t own 1 of these, so it stayed as it was.')
  })

  it('adds the skip tally after the count', () => {
    expect(attributesOutcome({ filesProcessed: 5, filesSkipped: 2, attributeSkips: { ...NONE, notOwner: 2 } })).toBe(
      'Changed the attributes of 3 items. You don’t own 2 of these, so they stayed as they were.',
    )
  })

  it('says nothing changed when every item stayed', () => {
    expect(attributesOutcome({ filesProcessed: 0, filesSkipped: 0, attributeSkips: { ...NONE, link: 1 } })).toBe(
      'Nothing changed. Skipped 1 link: Cmdr never changes or follows a link.',
    )
  })
})
