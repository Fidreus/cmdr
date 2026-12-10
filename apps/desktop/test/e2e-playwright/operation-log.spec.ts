/**
 * E2E for the beta "Operation log" dialog: it opens BOTH from the View menu
 * item and from the ⌘⌥L keyboard shortcut, and renders with the BETA badge.
 * Undo (`edit.undo`, ⌘Z / Ctrl+Z) opens it too, outside a text field; inside
 * one it undoes the field's typing instead.
 *
 * The menu path uses `dispatchMenuCommand` (menu click → on_menu_event →
 * execute-command, exactly what the native menu emits). The shortcut path
 * dispatches a real keydown so it exercises `handleGlobalKeyDown` →
 * `lookupCommand('⌘⌥L')` → the `log.operationLog` handler — the same JS dispatch a
 * key press hits. The instance's journal may be empty, so the assertion is that
 * the dialog and its BETA badge render (grouped-row rendering + paging are
 * covered by the component/unit tests), not that any specific operation shows.
 */

import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { dispatchMenuCommand, dismissOverlay, ensureAppReady, keyEventInit } from './helpers.js'
import { defaultKeyInit } from './helpers/registry-keys.js'
import type { TauriPage } from '@srsholmes/tauri-playwright'

/** The dialog is open once its body element is in the DOM. */
function dialogOpen(page: TauriPage): Promise<boolean> {
  return page.evaluate<boolean>(`document.querySelector('#operation-log-body') !== null`)
}

/** The BETA stability badge is present in the open dialog's title. */
function betaBadgeShown(page: TauriPage): Promise<boolean> {
  return page.evaluate<boolean>(
    `(document.querySelector('.feature-status-badge')?.textContent || '').trim().toLowerCase() === 'beta'`,
  )
}

/** Dispatches the operation log's default key on this OS (⌘⌥L on macOS, Ctrl+Shift+L elsewhere). */
function pressOperationLogShortcut(page: TauriPage): Promise<void> {
  return page.evaluate(
    `document.dispatchEvent(new KeyboardEvent('keydown', ${keyEventInit(defaultKeyInit('log.operationLog'))}))`,
  )
}

test.describe('Operation log dialog', () => {
  test.describe.configure({ timeout: waitBudget(30000) })

  test.beforeEach(async ({ tauriPage }) => {
    await ensureAppReady(tauriPage)
  })

  test('opens from the View menu item with the BETA badge', async ({ tauriPage }) => {
    const page = tauriPage as TauriPage
    await dispatchMenuCommand(page, 'log.operationLog')

    await expect.poll(() => dialogOpen(page), { timeout: waitBudget(3000) }).toBe(true)
    expect(await betaBadgeShown(page)).toBe(true)

    await dismissOverlay(page)
    await expect.poll(() => dialogOpen(page), { timeout: waitBudget(3000) }).toBe(false)
  })

  test('opens from the ⌘⌥L keyboard shortcut with the BETA badge', async ({ tauriPage }) => {
    const page = tauriPage as TauriPage
    // Re-press inside the poll: the menu test above fired `log.operationLog` from
    // the `menu` source, and the cross-source double-fire guard (dispatch-dedup.ts,
    // 300ms window) drops a `keyboard` fire of the same command inside that window.
    // A dropped fire doesn't refresh the window, so pressing again once it lapses
    // opens the dialog — an active probe, not a fixed wait. `openOperationLog()` is
    // idempotent, so extra presses after it opens are harmless.
    await expect
      .poll(
        async () => {
          await pressOperationLogShortcut(page)
          return dialogOpen(page)
        },
        { timeout: waitBudget(5000) },
      )
      .toBe(true)
    expect(await betaBadgeShown(page)).toBe(true)

    await dismissOverlay(page)
    await expect.poll(() => dialogOpen(page), { timeout: waitBudget(3000) }).toBe(false)
  })

  // Edit > Undo (⌘Z) and Ctrl+Z open the log, ❌ never undoing a file operation by themselves.
  // `execute-command` is what the macOS menu's Undo row sends the main window.
  test('opens from Undo outside a text field', async ({ tauriPage }) => {
    const page = tauriPage as TauriPage
    await dispatchMenuCommand(page, 'edit.undo')

    await expect.poll(() => dialogOpen(page), { timeout: waitBudget(3000) }).toBe(true)

    await dismissOverlay(page)
    await expect.poll(() => dialogOpen(page), { timeout: waitBudget(3000) }).toBe(false)
  })

  // In a text field, Undo is the field's own text undo, through the real engine's undo stack.
  test('undoes a focused text field’s typing from Undo, and leaves the log shut', async ({ tauriPage }) => {
    const page = tauriPage as TauriPage
    const fieldId = 'e2e-undo-field'
    await page.evaluate(`(function(){
        var field = document.createElement('input');
        field.id = ${JSON.stringify(fieldId)};
        document.body.append(field);
        field.focus();
        document.execCommand('insertText', false, 'typed');
    })()`)
    const fieldValue = (): Promise<string | null> =>
      page.evaluate<string | null>(`document.getElementById(${JSON.stringify(fieldId)})?.value ?? null`)
    try {
      expect(await fieldValue()).toBe('typed')

      await dispatchMenuCommand(page, 'edit.undo')

      await expect.poll(fieldValue, { timeout: waitBudget(3000) }).toBe('')
      expect(await dialogOpen(page)).toBe(false)
    } finally {
      await page.evaluate(`document.getElementById(${JSON.stringify(fieldId)})?.remove()`)
    }
  })
})
