/**
 * Tier 3 a11y tests for `PackageBadgeIcon.svelte`.
 *
 * The full-color openable badge on a document or app package's file icon. A bare inline svg with no ARIA of its own:
 * callers reach it through `Icon` (`name="package-badge"`), decorative on a file row (the row's name says
 * the kind), or labelled where it stands alone.
 */
import { describe, it, expect } from 'vitest'
import { mount, tick } from 'svelte'
import PackageBadgeIcon from './PackageBadgeIcon.svelte'
import Icon from '../Icon.svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

function host(): HTMLElement {
  const target = document.createElement('div')
  document.body.appendChild(target)
  return target
}

describe('PackageBadgeIcon a11y', () => {
  it('decorative glyph has no a11y violations', async () => {
    const target = host()
    mount(PackageBadgeIcon, { target, props: { width: 11, height: 11, 'aria-hidden': 'true' } })
    await tick()
    await expectNoA11yViolations(target)
  })

  it('through Icon, an unnamed glyph is hidden and a labelled one is an image with that name', async () => {
    const decorative = host()
    mount(Icon, { target: decorative, props: { name: 'package-badge', size: 11 } })
    const labelled = host()
    mount(Icon, { target: labelled, props: { name: 'package-badge', size: 11, 'aria-label': 'Badge' } })
    await tick()

    expect(decorative.querySelector('svg')?.getAttribute('aria-hidden')).toBe('true')
    expect(labelled.querySelector('svg')?.getAttribute('role')).toBe('img')
    await expectNoA11yViolations(labelled)
  })
})
