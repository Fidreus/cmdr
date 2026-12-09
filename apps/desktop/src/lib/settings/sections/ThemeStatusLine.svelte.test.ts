/**
 * The status line under the Theme row: every problem variant, Rust's and the frontend's, worded
 * with its line and column; "no problems" for a clean file; the one-mode note; and text from the
 * user's file rendering as text, never markup.
 */

import { describe, it, expect, afterEach } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import type { ActiveTheme, ModePayload, ThemePayload, ThemeProblem } from '#lib/ipc/bindings.js'
import type { FrontendThemeProblem } from '#lib/theme/theme-problems.js'
import { PROBLEM_SAMPLES } from '#lib/theme/theme-problem-fixtures.js'
import ThemeStatusLine from './ThemeStatusLine.svelte'

const mode: ModePayload = { inputs: { background: '#ffffffff' }, systemAccent: false, windowFill: '#ffffffff' }

function payload(partial: Partial<ThemePayload> = {}): ThemePayload {
  return { appearance: 'system', light: mode, dark: mode, fonts: {}, statuses: [], problems: [], ...partial }
}

function theme(partial: Partial<ActiveTheme> = {}): ActiveTheme {
  return {
    selection: 'file:ocean.toml',
    payload: payload(),
    problems: [],
    accentOverridden: false,
    appearanceOverridden: false,
    ...partial,
  }
}

let target: HTMLDivElement
let component: ReturnType<typeof mount> | undefined

async function render(
  answer: ActiveTheme | null,
  notes: FrontendThemeProblem[] = [],
  listProblems: ThemeProblem[] = [],
): Promise<HTMLElement> {
  target = document.createElement('div')
  document.body.appendChild(target)
  component = mount(ThemeStatusLine, { target, props: { theme: answer, notes, listProblems } })
  await tick()
  const status = target.querySelector<HTMLElement>('[role="status"]')
  if (!status) throw new Error('no status line')
  return status
}

function items(status: HTMLElement): string[] {
  return Array.from(status.querySelectorAll('li')).map((li) => li.textContent.replace(/\s+/g, ' ').trim())
}

afterEach(() => {
  if (component) void unmount(component)
  component = undefined
  target.remove()
})

describe('ThemeStatusLine', () => {
  it('says a clean file has no problems', async () => {
    const status = await render(theme())
    expect(status.textContent.trim()).toBe('No problems in ocean.toml. Each save shows up here.')
    expect(status.querySelector('code')?.textContent).toBe('ocean.toml')
  })

  it('says nothing for the house look', async () => {
    const status = await render(theme({ selection: 'cmdr', payload: null }))
    expect(status.textContent.trim()).toBe('')
  })

  it.each(Object.entries(PROBLEM_SAMPLES))('words %s', async (_type, sample) => {
    const frontend = sample.problem.kind.type === 'fontNotInstalled' || sample.problem.kind.type === 'lowContrast'
    const status = frontend
      ? await render(theme(), [sample.problem as FrontendThemeProblem])
      : await render(theme({ problems: [sample.problem as ThemeProblem] }))
    expect(items(status)).toEqual([sample.text])
  })

  it('heads the list with the count of things to fix, leaving reserved-key notes out of it', async () => {
    const status = await render(
      theme({
        payload: payload({
          problems: [PROBLEM_SAMPLES.unknownKey.problem, PROBLEM_SAMPLES.reservedKey.problem] as ThemeProblem[],
        }),
        problems: [PROBLEM_SAMPLES.emptyFile.problem as ThemeProblem],
      }),
    )
    expect(status.querySelector('p')?.textContent.trim()).toBe('2 things to fix in ocean.toml:')
    expect(items(status)).toHaveLength(3)
  })

  it('reads clean with only an informational note', async () => {
    const status = await render(
      theme({ payload: payload({ problems: [PROBLEM_SAMPLES.reservedKey.problem] as ThemeProblem[] }) }),
    )
    expect(status.querySelector('p')?.textContent.trim()).toBe('No problems in ocean.toml. Each save shows up here.')
  })

  it("lists the theme list's own problems", async () => {
    const status = await render(
      theme({ selection: 'cmdr', payload: null }),
      [],
      [PROBLEM_SAMPLES.tooManyFiles.problem as ThemeProblem],
    )
    expect(items(status)).toEqual([PROBLEM_SAMPLES.tooManyFiles.text])
  })

  it('says a one-mode theme shows the house look in the mode it lacks', async () => {
    const status = await render(theme({ payload: payload({ dark: null }) }))
    expect(status.textContent).toContain('This theme only has light colors, so in dark mode Cmdr shows its own look.')
  })

  it('says nothing about a missing mode the theme never shows', async () => {
    const status = await render(theme({ payload: payload({ appearance: 'dark', light: null }) }))
    expect(status.textContent).not.toContain('only has')
  })

  it('renders a key from the file as text, never markup', async () => {
    const evil = '<img src=x onerror=alert(1)>'
    const status = await render(
      theme({
        payload: payload({
          problems: [{ at: { line: 1, column: 1 }, kind: { type: 'unknownKey', key: evil, suggestion: null } }],
        }),
      }),
    )
    expect(status.querySelector('img')).toBeNull()
    expect(status.querySelector('li code')?.textContent).toBe(evil)
  })
})
