import { describe, expect, it } from 'vitest'
import { progressTitle, type ProgressTitleState } from './transfer-progress-title'

const RUNNING: ProgressTitleState = {
  operationType: 'move',
  zipEdit: null,
  opKind: 'move',
  phase: 'copying',
  filesTotal: 9,
  finished: null,
  retryOf: null,
  selection: {},
  extracts: false,
  reversal: null,
  isRollingBack: false,
  cancelling: null,
  conflict: null,
  isPaused: false,
  isWaiting: false,
  isStarting: false,
  archivePhaseText: null,
}

describe('the title of a paused operation', () => {
  it.each([
    ['copying', 'Paused while moving'],
    ['comparing_both', 'Paused while comparing the files in both places'],
    ['deleting', 'Paused while removing the originals'],
    ['scanning', 'Paused'],
    [null, 'Paused'],
  ] as const)('says what a move was doing in its %s stage', (phase, title) => {
    expect(progressTitle({ ...RUNNING, isPaused: true, phase })).toBe(title)
  })

  it('is "Paused" alone for a copy and a delete, which have the one stage', () => {
    const copy = { ...RUNNING, isPaused: true, operationType: 'copy', opKind: 'copy' } as const
    expect(progressTitle(copy)).toBe('Paused')
    const removal = { ...copy, operationType: 'delete', opKind: 'delete', phase: 'deleting' } as const
    expect(progressTitle(removal)).toBe('Paused')
  })
})

it('says that an operation behind another one waits, whatever it is to do', () => {
  expect(progressTitle({ ...RUNNING, isWaiting: true, phase: null })).toBe('Waiting')
  expect(progressTitle({ ...RUNNING, isWaiting: true, phase: 'scanning' })).toBe('Waiting')
})
