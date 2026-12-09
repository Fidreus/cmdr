/**
 * The Theme row's own parts: the dropdown with "Create starter theme" (enabled, and disabled with
 * its note named), and the status line with problems listed.
 */

import { describe, it, vi } from 'vitest'
import { mount, tick } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import type { ActiveTheme, ThemeProblem } from '#lib/ipc/bindings.js'
import { PROBLEM_SAMPLES } from '#lib/theme/theme-problem-fixtures.js'
import ThemeSelect from './ThemeSelect.svelte'
import ThemeStatusLine from './ThemeStatusLine.svelte'

vi.mock('#lib/settings/index.js', () => ({
  getSetting: () => 'cmdr',
  setSetting: vi.fn(),
  onSpecificSettingChange: () => () => {},
}))

vi.mock('#lib/tauri-commands/index.js', () => ({
  listThemes: () =>
    Promise.resolve({
      entries: [
        {
          value: 'cmdr',
          source: 'house',
          name: null,
          fileName: null,
          builtIn: null,
          showFileName: false,
          status: 'clean',
        },
        {
          value: 'retro-blue',
          source: 'builtIn',
          name: 'Retro blue',
          fileName: null,
          builtIn: 'retro-blue',
          showFileName: false,
          status: 'clean',
        },
      ],
      problems: [],
    }),
  createStarterTheme: vi.fn(),
  openThemesFolder: vi.fn(),
  requestRevealPath: vi.fn(),
  getActiveTheme: () => new Promise(() => {}),
  onCmdrThemeChanged: () => Promise.resolve(() => {}),
  setThemeSupport: () => Promise.resolve(),
}))

async function expectClean(mountInto: (target: HTMLElement) => void): Promise<void> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mountInto(target)
  await tick()
  await tick()
  await expectNoA11yViolations(target)
}

const answer: ActiveTheme = {
  selection: 'file:ocean.toml',
  payload: null,
  problems: [PROBLEM_SAMPLES.unknownKey.problem, PROBLEM_SAMPLES.fileRenamed.problem] as ThemeProblem[],
  accentOverridden: false,
  appearanceOverridden: false,
}

describe('the Theme row', () => {
  it('the dropdown and its starter link have no a11y violations', async () => {
    await expectClean((target) => mount(ThemeSelect, { target, props: { ariaLabel: 'Theme' } }))
  })

  it('the disabled dropdown, described by its note, has no a11y violations', async () => {
    await expectClean((target) => {
      const note = document.createElement('p')
      note.id = 'theme-note'
      note.textContent = 'Themes need a newer system web view.'
      target.appendChild(note)
      mount(ThemeSelect, { target, props: { ariaLabel: 'Theme', disabled: true, ariaDescribedBy: 'theme-note' } })
    })
  })

  it('the status line listing problems has no a11y violations', async () => {
    await expectClean((target) =>
      mount(ThemeStatusLine, { target, props: { theme: answer, notes: [], listProblems: [] } }),
    )
  })
})
