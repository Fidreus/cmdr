/**
 * Tests for the open-with rules wrappers: a refused change survives the throw as its typed
 * reason, and the read-only calls answer empty where rules aren't offered (the backend
 * errors there), so Settings draws an empty card instead of a broken one.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'

const listeners = vi.hoisted(() => ({
  rulesChanged: undefined as undefined | ((event: { payload: unknown }) => void),
  setByMenu: undefined as undefined | ((event: { payload: unknown }) => void),
}))

vi.mock('#lib/ipc/bindings.js', () => ({
  commands: {
    openRulesList: vi.fn(),
    openRulesSave: vi.fn(),
    openRulesRemove: vi.fn(),
    openRulesAppsForExtensions: vi.fn(),
    openRulesPickApp: vi.fn(),
  },
  events: {
    openRulesChanged: {
      listen: vi.fn((cb: (event: { payload: unknown }) => void) => {
        listeners.rulesChanged = cb
        return Promise.resolve(() => {})
      }),
    },
    openRuleSetByMenu: {
      listen: vi.fn((cb: (event: { payload: unknown }) => void) => {
        listeners.setByMenu = cb
        return Promise.resolve(() => {})
      }),
    },
  },
}))

import { commands } from '#lib/ipc/bindings.js'
import type { OpenRule, OpenRuleView, RuleApp } from '#lib/ipc/bindings.js'
import {
  asOpenRuleRefusal,
  onOpenRuleSetByMenu,
  onOpenRulesChanged,
  OpenRuleRefused,
  openRulesAppsForExtensions,
  openRulesList,
  openRulesPickApp,
  openRulesRemove,
  openRulesSave,
} from './open-rules'

const player: RuleApp = {
  bundleId: 'com.example.player',
  path: '/Applications/Test Player.app',
  displayName: 'Test Player',
}
const rule: OpenRule = { extensions: ['flac'], open: player, view: null, edit: null }
const view: OpenRuleView = { rule, open: { resolvedPath: player.path, icon: null }, view: null, edit: null }

beforeEach(() => {
  vi.clearAllMocks()
})

describe('open-rules wrappers', () => {
  it('lists the rules the backend answers', async () => {
    vi.mocked(commands.openRulesList).mockResolvedValueOnce([view])
    expect(await openRulesList()).toEqual([view])
  })

  it('lists no rules where the backend refuses to answer', async () => {
    vi.mocked(commands.openRulesList).mockRejectedValueOnce(new Error('not offered here'))
    expect(await openRulesList()).toEqual([])
  })

  it('answers the list after a save', async () => {
    vi.mocked(commands.openRulesSave).mockResolvedValueOnce({ status: 'ok', data: [view] })
    expect(await openRulesSave(null, rule)).toEqual([view])
    expect(commands.openRulesSave).toHaveBeenCalledWith(null, rule)
  })

  it('throws a refused save as its typed reason', async () => {
    const refusal = { kind: 'extensionTaken', extension: 'flac', ruleIndex: 0 } as const
    vi.mocked(commands.openRulesSave).mockResolvedValueOnce({ status: 'error', error: refusal })
    const caught: unknown = await openRulesSave(null, rule).catch((error: unknown) => error)
    expect(caught).toBeInstanceOf(OpenRuleRefused)
    expect(asOpenRuleRefusal(caught)).toEqual(refusal)
  })

  it('throws a refused remove as its typed reason', async () => {
    vi.mocked(commands.openRulesRemove).mockResolvedValueOnce({ status: 'error', error: { kind: 'indexOutOfRange' } })
    const caught: unknown = await openRulesRemove(3).catch((error: unknown) => error)
    expect(asOpenRuleRefusal(caught)).toEqual({ kind: 'indexOutOfRange' })
  })

  it('reads an unrelated error as no refusal', () => {
    expect(asOpenRuleRefusal(new Error('something else'))).toBeNull()
  })

  it('passes the app chooser through, and offers none where the backend refuses', async () => {
    const choice = { app: player, icon: null, isDefault: true }
    vi.mocked(commands.openRulesAppsForExtensions).mockResolvedValueOnce([choice])
    expect(await openRulesAppsForExtensions(['flac'])).toEqual([choice])
    vi.mocked(commands.openRulesAppsForExtensions).mockRejectedValueOnce(new Error('not offered here'))
    expect(await openRulesAppsForExtensions(['flac'])).toEqual([])
  })

  it('answers the picked app, and a cancel or a refusal as null', async () => {
    vi.mocked(commands.openRulesPickApp).mockResolvedValueOnce(player)
    expect(await openRulesPickApp()).toEqual(player)
    vi.mocked(commands.openRulesPickApp).mockResolvedValueOnce(null)
    expect(await openRulesPickApp()).toBeNull()
    vi.mocked(commands.openRulesPickApp).mockRejectedValueOnce(new Error('not offered here'))
    expect(await openRulesPickApp()).toBeNull()
  })

  it('hands a change listener the whole new list', async () => {
    const handler = vi.fn()
    await onOpenRulesChanged(handler)
    listeners.rulesChanged?.({ payload: { rules: [view] } })
    expect(handler).toHaveBeenCalledWith([view])
  })

  it('hands a menu listener what the menu set', async () => {
    const handler = vi.fn()
    await onOpenRuleSetByMenu(handler)
    listeners.setByMenu?.({ payload: { extension: 'flac', appName: 'Test Player' } })
    expect(handler).toHaveBeenCalledWith({ extension: 'flac', appName: 'Test Player' })
  })
})
