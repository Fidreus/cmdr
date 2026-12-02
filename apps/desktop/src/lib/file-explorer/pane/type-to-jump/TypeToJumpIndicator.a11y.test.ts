/**
 * Tier 3 a11y tests for `TypeToJumpIndicator.svelte`.
 *
 * Tooltip-like overlay surfaced in the bottom-right of the pane while the
 * user is typing for in-directory navigation. Three states:
 *
 * - Hidden: the component renders nothing (no DOM node).
 * - Active: visible with a fresh buffer, indicator says "Jump: …".
 * - Stale: buffer reset fired, indicator still visible, italic + dim.
 *
 * It's visual only, never a live region: it mounts with its text, and a region
 * inserted together with its message may say nothing. A jump speaks through the
 * cursor row it lands on, and the filter's match count through the pane's one
 * live region (`pane-status-announcer.svelte.ts`).
 *
 * Plus a `prefers-reduced-motion: reduce` check that the CSS turns off the
 * opacity/font-style transitions.
 */

import { describe, it, expect } from 'vitest'
import { mount, tick } from 'svelte'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

import TypeToJumpIndicator from './TypeToJumpIndicator.svelte'

const here = path.dirname(fileURLToPath(import.meta.url))

/** A fresh container, appended to the document and ready to mount into. */
function container(): HTMLDivElement {
  const target = document.createElement('div')
  document.body.appendChild(target)
  return target
}

describe('TypeToJumpIndicator a11y', () => {
  it('hidden state renders nothing (no DOM node)', async () => {
    const target = container()
    mount(TypeToJumpIndicator, {
      target,
      props: { buffer: '', visible: false, stale: false },
    })
    await tick()
    // Nothing visible: the {#if visible} guard removes the element entirely.
    expect(target.querySelector('.type-to-jump-indicator')).toBeNull()
    await expectNoA11yViolations(target)
  })

  it('active state shows the buffer and is no live region of its own', async () => {
    for (const kind of ['jump', 'filter'] as const) {
      const target = container()
      mount(TypeToJumpIndicator, {
        target,
        props: { buffer: 'fil', visible: true, stale: false, kind, onClear: () => {} },
      })
      await tick()

      const el = target.querySelector('.type-to-jump-indicator')
      expect(el).not.toBeNull()
      expect(el?.textContent).toContain('fil')
      expect(el?.querySelector('[role="status"], [aria-live]')).toBeNull()
      await expectNoA11yViolations(target)
      target.remove()
    }
  })

  it('stale state dims the chip', async () => {
    const target = container()
    mount(TypeToJumpIndicator, {
      target,
      props: { buffer: 'co', visible: true, stale: true },
    })
    await tick()

    const el = target.querySelector('.type-to-jump-indicator')
    expect(el?.classList.contains('is-stale')).toBe(true)
    await expectNoA11yViolations(target)
  })

  it('prefers-reduced-motion: reduce disables the CSS transition', () => {
    // jsdom doesn't evaluate `prefers-reduced-motion` against `getComputedStyle`,
    // and the Svelte vite plugin processes the component's scoped CSS through
    // a separate stylesheet that doesn't materialize as a `<style>` tag in
    // jsdom either. So we assert the contract at the source: the component
    // contains a `prefers-reduced-motion: reduce` block setting `transition:
    // none` on the indicator. If the rule disappears, this catches it.
    const source = readFileSync(path.join(here, 'TypeToJumpIndicator.svelte'), 'utf8')
    expect(source).toMatch(/prefers-reduced-motion:\s*reduce/)
    expect(source).toMatch(/transition:\s*none/)
  })
})
