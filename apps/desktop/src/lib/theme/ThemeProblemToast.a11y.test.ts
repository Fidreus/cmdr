/**
 * Every problem's words (`ThemeProblemText`), and the theme toast's body: axe-clean, its actions reachable by keyboard (real buttons in the tab
 * order), and the file's text rendered as text.
 */

import { describe, it, expect, vi } from 'vitest'
import { mount, tick, type ComponentProps } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import type { ThemeProblem } from '#lib/ipc/bindings.js'
import ThemeProblemToast from './ThemeProblemToast.svelte'
import ThemeProblemText from './ThemeProblemText.svelte'
import { PROBLEM_SAMPLES } from './theme-problem-fixtures'

const problems = [PROBLEM_SAMPLES.unknownKey.problem, PROBLEM_SAMPLES.badColor.problem] as ThemeProblem[]

async function render(props: Omit<ComponentProps<typeof ThemeProblemToast>, 'fileName'>): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(ThemeProblemToast, { target, props: { fileName: 'ocean.toml', ...props } })
  await tick()
  return target
}

describe('the theme toast body', () => {
  it('has no a11y violations', async () => {
    const target = await render({ problems, onOpenFile: vi.fn(), onShowAll: vi.fn() })
    await expectNoA11yViolations(target)
  })

  it('names the file, words the first problem with did-you-mean, and counts the rest', async () => {
    const target = await render({ problems, onOpenFile: vi.fn(), onShowAll: vi.fn() })
    const text = target.textContent.replace(/\s+/g, ' ')
    expect(text).toContain('ocean.toml has 2 problems')
    expect(text).toContain('Line 12, column 5: Cmdr doesn’t know txet-muted. Did you mean text-muted?')
    expect(text).toContain('And one more.')
  })

  it('offers its actions as keyboard-reachable buttons', async () => {
    const onOpenFile = vi.fn()
    const onShowAll = vi.fn()
    const target = await render({ problems, onOpenFile, onShowAll })
    const buttons = Array.from(target.querySelectorAll('button'))
    expect(buttons.map((b) => b.textContent.trim())).toEqual(['Show all problems', 'Open file'])
    for (const button of buttons) expect(button.tabIndex).toBe(0)
    buttons[1].focus()
    expect(document.activeElement).toBe(buttons[1])
    buttons[1].click()
    buttons[0].click()
    expect(onOpenFile).toHaveBeenCalledOnce()
    expect(onShowAll).toHaveBeenCalledOnce()
  })

  it('drops "Open file" while the file is gone', async () => {
    const target = await render({ problems: problems.slice(0, 1), onShowAll: vi.fn() })
    expect(Array.from(target.querySelectorAll('button')).map((b) => b.textContent.trim())).toEqual([])
  })
})

describe('a problem, worded', () => {
  it.each(Object.entries(PROBLEM_SAMPLES))('%s has no a11y violations', async (_type, sample) => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    mount(ThemeProblemText, { target, props: { problem: sample.problem } })
    await tick()
    await expectNoA11yViolations(target)
  })
})
