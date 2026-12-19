import { describe, expect, it } from 'vitest'
import { refuseIfPaneMoved, TypedRefusal } from './typed-refusal'

describe('refuseIfPaneMoved', () => {
  it('hands back the pane folder when it is the one the backend checked', () => {
    expect(refuseIfPaneMoved('/Users/x/Documents', '/Users/x/Documents')).toBe('/Users/x/Documents')
  })

  it('hands it back when the backend sent no folder (an older caller)', () => {
    expect(refuseIfPaneMoved('/Users/x/Documents', undefined)).toBe('/Users/x/Documents')
  })

  it('refuses typed when the pane moved since the backend looked, so nothing lands unchecked', () => {
    let caught: unknown
    try {
      refuseIfPaneMoved('/Users/x/.ssh', '/Users/x/Documents')
    } catch (e) {
      caught = e
    }
    expect(caught).toBeInstanceOf(TypedRefusal)
    expect((caught as TypedRefusal).refusal).toBe('paneMoved')
  })
})
