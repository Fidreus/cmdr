/**
 * `ProgressBar`'s shimmer switch.
 *
 * The shimmer says "this is moving". A bar that ISN'T moving (a paused
 * operation) must not keep sweeping, so the fill carries the `animated` class
 * only while the caller says the bar is live. The stylesheet then adds the
 * sweep, and only under `prefers-reduced-motion: no-preference`.
 */

import { describe, it, expect, beforeEach } from 'vitest'
import { mount, flushSync } from 'svelte'
import ProgressBar from './ProgressBar.svelte'

function render(props: { value: number | null; animated?: boolean; ariaValuetext?: string }): HTMLElement {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(ProgressBar, { target, props })
  flushSync()
  return target
}

beforeEach(() => {
  document.body.innerHTML = ''
})

describe('ProgressBar', () => {
  it('shimmers by default, so every existing bar keeps its sweep', () => {
    const target = render({ value: 0.4 })
    expect(target.querySelector('.fill')?.classList.contains('animated')).toBe(true)
  })

  it('drops the shimmer when the bar is not moving', () => {
    const target = render({ value: 0.4, animated: false })
    expect(target.querySelector('.fill')?.classList.contains('animated')).toBe(false)
  })
})

describe('ProgressBar: indeterminate', () => {
  it('shows a busy bar with no value when the total is unknown', () => {
    const target = render({ value: null, ariaValuetext: '48 MB' })
    const bar = target.querySelector('[role="progressbar"]')
    const fill = target.querySelector('.fill')

    expect(fill?.classList.contains('indeterminate')).toBe(true)
    // An unknown amount has no width to set: the stylesheet owns the busy segment.
    expect(fill?.getAttribute('style') ?? '').not.toContain('width')
    // ARIA: an indeterminate progressbar carries no value, so readers say "busy", not "0 percent".
    expect(bar?.hasAttribute('aria-valuenow')).toBe(false)
    expect(bar?.hasAttribute('aria-valuemin')).toBe(false)
    expect(bar?.hasAttribute('aria-valuemax')).toBe(false)
    expect(bar?.getAttribute('aria-valuetext')).toBe('48 MB')
  })

  it('becomes a normal bar again once a value arrives', () => {
    const target = render({ value: 0.3 })
    expect(target.querySelector('.fill')?.classList.contains('indeterminate')).toBe(false)
    expect(target.querySelector('[role="progressbar"]')?.getAttribute('aria-valuenow')).toBe('30')
  })
})
