import { describe, it, expect } from 'vitest'
import { archiveEnterHint } from './archive-enter-hint'

const both = { openInDefaultApp: true, browseInside: true }
const none = { openInDefaultApp: false, browseInside: false }

describe('archiveEnterHint', () => {
  it('names the open key under Browse and the browse key under Open', () => {
    expect(archiveEnterHint('browse', both)).toBe('openInstead')
    expect(archiveEnterHint('open', both)).toBe('browseInstead')
  })

  it('names both keys under Ask', () => {
    expect(archiveEnterHint('ask', both)).toBe('both')
  })

  it('names only a key that runs its command', () => {
    expect(archiveEnterHint('browse', { openInDefaultApp: false, browseInside: true })).toBeNull()
    expect(archiveEnterHint('open', { openInDefaultApp: true, browseInside: false })).toBeNull()
    expect(archiveEnterHint('ask', { openInDefaultApp: false, browseInside: true })).toBe('browseInstead')
    expect(archiveEnterHint('ask', { openInDefaultApp: true, browseInside: false })).toBe('openInstead')
    expect(archiveEnterHint('ask', none)).toBeNull()
  })
})
