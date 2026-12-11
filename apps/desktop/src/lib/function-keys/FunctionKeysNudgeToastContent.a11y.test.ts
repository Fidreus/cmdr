import { describe, it, vi } from 'vitest'
import { mount, tick } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

vi.mock('./function-keys-nudge-answer', () => ({
  declineFunctionKeys: vi.fn(),
  acceptFunctionKeys: vi.fn(),
}))

import FunctionKeysNudgeToastContent from './FunctionKeysNudgeToastContent.svelte'

describe('the "use F-keys in Cmdr" toast', () => {
  it('has no a11y violations', async () => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    mount(FunctionKeysNudgeToastContent, { target, props: { toastId: 'function-keys-nudge' } })
    await tick()
    await expectNoA11yViolations(target)
  })
})
