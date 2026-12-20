import { describe, expect, it } from 'vitest'

import { pressRollbackConfirm, registerRollbackConfirmer } from './rollback-confirmers'

describe('rollback confirmers', () => {
  it('answers null when no question is mounted', async () => {
    expect(await pressRollbackConfirm()).toBeNull()
  })

  it('presses the question on top, and a host that stops in place reads as stopping', async () => {
    const offOlder = registerRollbackConfirmer(() => ({ status: 'dispatched', inverseOpId: 'older' }))
    const offTop = registerRollbackConfirmer(() => undefined)
    expect(await pressRollbackConfirm()).toEqual({ status: 'dispatched', inverseOpId: null })
    offTop()
    expect(await pressRollbackConfirm()).toEqual({ status: 'dispatched', inverseOpId: 'older' })
    offOlder()
    offOlder()
    expect(await pressRollbackConfirm()).toBeNull()
  })

  it('waits for a host whose yes is async', async () => {
    const off = registerRollbackConfirmer(() =>
      Promise.resolve({ status: 'refused' as const, refusal: { kind: 'alreadyStopping' as const } }),
    )
    expect(await pressRollbackConfirm()).toEqual({ status: 'refused', refusal: { kind: 'alreadyStopping' } })
    off()
  })
})
