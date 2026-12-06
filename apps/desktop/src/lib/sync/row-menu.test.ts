import { describe, expect, it } from 'vitest'
import type { SyncEntry, SyncRow } from '#lib/tauri-commands/sync.js'
import { rowMenuSections, type RowMenuWords } from './row-menu'

const words: RowMenuWords = {
  copyToRight: 'Copy from left to right',
  copyToLeft: 'Copy from right to left',
  delete: 'Delete the file',
  skip: 'Skip or plan again',
  reset: 'Go back to the planned action',
  reverse: 'Reverse the direction',
  viewLeft: 'View the left file',
  viewRight: 'View the right file',
  compareByContent: 'Compare by content…',
}

const entry = (kind: SyncEntry['kind']): SyncEntry => ({
  name: 'test_file.txt',
  size: kind === 'dir' ? null : 5,
  mtime: 1_700_000_000,
  kind,
  holdsUnlisted: false,
})

function row(left: SyncEntry | null, right: SyncEntry | null, verdict: SyncRow['verdict'] = 'differs'): SyncRow {
  return {
    itemId: 0,
    depth: 0,
    isFolder: left?.kind === 'dir' || right?.kind === 'dir',
    expanded: false,
    hasChildren: false,
    name: 'test_file.txt',
    left,
    right,
    verdict,
    action: 'nothing',
    defaultAction: 'nothing',
    userChanged: false,
    isUndecided: false,
    choices: ['nothing'],
    undecidedReason: null,
  }
}

function compareItem(target: SyncRow) {
  return rowMenuSections(target, words)
    .flatMap((section) => section.items)
    .find((item) => item.value === 'compareByContent')
}

describe('rowMenuSections', () => {
  it('offers Compare by content on a file pair, equal or not, with its own key', () => {
    for (const verdict of ['equal', 'differs'] as const) {
      const item = compareItem(row(entry('file'), entry('file'), verdict))
      expect(item?.label).toBe('Compare by content…')
      expect(item?.disabled).toBe(false)
      expect(item?.data).toEqual({ intent: { kind: 'compareFiles' }, commandId: 'synchronizeFolders.compareByContent' })
    }
  })

  it('leaves Compare by content out where there aren’t two files', () => {
    expect(compareItem(row(entry('file'), null, 'leftOnly'))).toBeUndefined()
    expect(compareItem(row(null, entry('file'), 'rightOnly'))).toBeUndefined()
    expect(compareItem(row(entry('dir'), entry('dir'), 'equal'))).toBeUndefined()
    expect(compareItem(row(entry('file'), entry('symlink')))).toBeUndefined()
    expect(compareItem(row(entry('file'), entry('dir')))).toBeUndefined()
  })
})
