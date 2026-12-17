/**
 * Return in the Change attributes dialog never changes anything from a footer button other than
 * Change, on any desktop (`#lib/ui/DETAILS.md` § Platform conventions): it changes data on many
 * files, possibly recursively.
 */

import { describe, expect, it, onTestFinished, vi } from 'vitest'
import { flushSync, mount, tick, unmount } from 'svelte'
import type { AttributesOverview } from '#lib/ipc/bindings.js'
import { withConventions } from '#lib/platform/test-platform.js'
import { ALL_CONVENTION_DESKTOPS, pressReturnOnFooterButtons } from '#lib/ui/test-return-safety.js'

vi.mock('#lib/tauri-commands/index.js', () => ({
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  cancelAttributesSummary: vi.fn(() => Promise.resolve()),
}))

import ChangeAttributesDialog from './ChangeAttributesDialog.svelte'

const OVERVIEW: AttributesOverview = {
  attributes: {
    unavailable: null,
    files: 1,
    folders: 0,
    links: 0,
    unreadable: 0,
    leftOut: 0,
    leftOutReason: null,
    canChangeMode: true,
    canChangeLocked: false,
    canChangeHidden: false,
    canChangeDos: false,
    modeOn: 0o644,
    modeMixed: 0,
    locked: 'off',
    hidden: 'off',
    dosReadOnly: null,
    dosHidden: 'off',
    dosSystem: 'off',
    dosArchive: 'off',
    anyHasAcl: false,
    anySystemLocked: false,
    homeFolder: null,
  },
  owner: { kind: 'one', name: 'test_user_1' },
  group: { kind: 'one', name: 'staff' },
  onlyName: 'notes.txt',
}

describe.each(ALL_CONVENTION_DESKTOPS)('the Change attributes dialog on %s', (desktop) => {
  it('never changes anything from Return on another footer button', async () => {
    onTestFinished(withConventions(desktop))
    const target = document.createElement('div')
    document.body.appendChild(target)
    const onConfirm = vi.fn()
    const dialog = mount(ChangeAttributesDialog, {
      target,
      props: { read: () => Promise.resolve({ kind: 'read', overview: OVERVIEW }), onConfirm, onCancel: () => {} },
    })
    onTestFinished(() => {
      void unmount(dialog)
      target.remove()
    })
    await tick()
    await tick()
    flushSync()
    // Touch a box so Change is enabled: a disabled default would prove nothing.
    target.querySelector<HTMLInputElement>('[role="grid"] input[type="checkbox"]')?.click()
    await tick()
    flushSync()
    const confirm = target.querySelector<HTMLButtonElement>('[data-dialog-default]')
    expect(confirm?.disabled).toBe(false)

    expect(pressReturnOnFooterButtons(target, (button) => button === confirm)).toBeGreaterThan(0)
    await tick()
    expect(onConfirm).not.toHaveBeenCalled()

    // The control: Return from the dialog itself still confirms.
    const panel = target.querySelector<HTMLElement>('[role="dialog"], [role="alertdialog"]')
    panel?.focus()
    panel?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
    await vi.waitFor(() => {
      expect(onConfirm).toHaveBeenCalledTimes(1)
    })
  })
})
