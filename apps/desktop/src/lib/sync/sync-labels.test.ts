import { describe, expect, it } from 'vitest'
import type { PlanAction, Verdict } from '#lib/tauri-commands/sync.js'
import {
  actionGlyph,
  actionWords,
  guardText,
  isSideProblem,
  problemText,
  refusalText,
  verdictWords,
  warningText,
  winningSide,
} from './sync-labels'

describe('actionGlyph', () => {
  it('draws → ← for copies, a leaning × for deletes, = and · for nothing, ? undecided', () => {
    const glyph = (action: PlanAction, verdict: Verdict = 'differs') => actionGlyph({ action, verdict })
    expect(glyph('copyToRight')).toEqual({ icon: 'arrow-right', tone: 'copy', lean: 'center' })
    expect(glyph('copyToLeft')).toEqual({ icon: 'arrow-left', tone: 'copy', lean: 'center' })
    expect(glyph('deleteLeft')).toEqual({ icon: 'x', tone: 'delete', lean: 'left' })
    expect(glyph('deleteRight')).toEqual({ icon: 'x', tone: 'delete', lean: 'right' })
    expect(glyph('nothing', 'equal').icon).toBe('equal')
    expect(glyph('nothing', 'leftNewer').icon).toBe('dot')
    expect(glyph('skip').icon).toBe('dot')
    expect(glyph('undecided')).toEqual({ icon: 'circle-question-mark', tone: 'attention', lean: 'center' })
  })
})

describe('words', () => {
  it('names every action and verdict', () => {
    expect(actionWords('copyToRight')).toBe('Copy to the right')
    expect(actionWords('undecided')).toBe('Not decided')
    expect(verdictWords('typeConflict')).toBe('A file on one side, a folder on the other')
    expect(verdictWords('contentPending')).toBe('Content not compared yet')
  })

  it('says which side wins: the newer copy or the only one', () => {
    expect(winningSide('leftOnly')).toBe('left')
    expect(winningSide('rightNewer')).toBe('right')
    expect(winningSide('differs')).toBeNull()
  })

  it('words a refused action by its typed reason, naming the side', () => {
    expect(refusalText({ type: 'sideNotWritten', side: 'left' })).toBe('This mode never changes the left folder.')
    expect(refusalText({ type: 'modeNeverDeletes' })).toBe('This mode never deletes. Use Mirror → to delete files.')
  })

  it('words a guard refusal with its numbers', () => {
    expect(guardText({ type: 'tooManyRemovals', side: 'right', removing: 1200, total: 2000, limitPercent: 50 })).toBe(
      'This would delete 1,200 of the 2,000 items on the right, more than the 50 % limit. Change the plan, or raise the limit in Settings.',
    )
    expect(guardText({ type: 'rootInsideRoute', side: 'right', route: 'archive' })).toBe(
      'The right folder is inside an archive, which a sync never writes to.',
    )
  })

  it('leaves out the warnings the review already shows as groups', () => {
    expect(warningText({ type: 'olderOverwritesNewer', count: 3 })).toBeNull()
    expect(warningText({ type: 'permanentDeletes', side: 'right', count: 3 })).toBeNull()
    expect(warningText({ type: 'unreadableFolders', count: 2 })).toBe(
      '2 folders couldn’t be read, so their files are left alone.',
    )
  })

  it('tells a side problem from the rest, and never says "error" or "failed"', () => {
    expect(isSideProblem({ type: 'rootUnreadable', side: 'left', error: { type: 'notFound' } as never })).toBe(true)
    expect(isSideProblem({ type: 'busy' })).toBe(false)
    for (const text of [
      problemText({ type: 'internal', detail: 'x' }),
      problemText({ type: 'couldntStart', error: {} as never }),
    ]) {
      expect(text.toLowerCase()).not.toMatch(/error|failed/)
    }
  })
})
