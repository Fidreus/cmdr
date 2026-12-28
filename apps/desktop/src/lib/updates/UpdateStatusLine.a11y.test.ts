/** Tier 3 a11y tests for `UpdateStatusLine.svelte`: a phase, and a failure with its report link. */

import { describe, expect, it, vi } from 'vitest'
import { mount, tick } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import type { UpdateStatusReadable } from './update-status-text'
import UpdateStatusLine from './UpdateStatusLine.svelte'

vi.mock('#lib/error-reporter/error-report-flow.svelte.js', () => ({ openErrorReportFor: vi.fn() }))

const downloading: UpdateStatusReadable = {
  status: 'downloading',
  failure: null,
  managed: null,
  license: null,
  unwritable: null,
  noBuild: false,
  updatesElsewhere: null,
  previousVersion: '0.69.0',
  nextVersion: '0.70.0',
}

describe('UpdateStatusLine a11y', () => {
  it.each([
    ['a phase', downloading, 'downloading v0.70.0'],
    ['a failure', { ...downloading, status: 'idle', failure: { phase: 'install' } }, 'Send error report…'],
  ] as const)('%s has no a11y violations', async (_name, update, words) => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    mount(UpdateStatusLine, { target, props: { update } })
    await tick()
    expect(target.textContent).toContain(words)
    await expectNoA11yViolations(target)
    target.remove()
  })
})
