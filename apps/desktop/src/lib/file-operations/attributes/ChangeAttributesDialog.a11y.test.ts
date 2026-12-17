/**
 * Tier 3 a11y for the Change attributes dialog: the full form (grid, octal field, flags, folder
 * options, a caution), the "nothing can change" answer, and the permissions grid on its own.
 */

import { afterEach, describe, it, vi } from 'vitest'
import { flushSync, mount, tick, unmount } from 'svelte'
import type { AttributesOverview, AttributesSummary } from '#lib/ipc/bindings.js'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

vi.mock('#lib/tauri-commands/index.js', () => ({
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  cancelAttributesSummary: vi.fn(() => Promise.resolve()),
}))

import ChangeAttributesDialog from './ChangeAttributesDialog.svelte'
import PermissionGrid from './PermissionGrid.svelte'
import { formFromOverview } from './attributes-form'

function overview(fields: Partial<AttributesSummary>): AttributesOverview {
  return {
    attributes: {
      unavailable: null,
      files: 2,
      folders: 1,
      links: 1,
      unreadable: 0,
      leftOut: 0,
      leftOutReason: null,
      canChangeMode: true,
      canChangeLocked: true,
      canChangeHidden: true,
      canChangeDos: true,
      modeOn: 0o600,
      modeMixed: 0o2044,
      locked: 'off',
      hidden: 'mixed',
      dosReadOnly: 'off',
      dosHidden: 'off',
      dosSystem: 'off',
      dosArchive: 'on',
      anyHasAcl: true,
      anySystemLocked: false,
      homeFolder: 'isHome',
      ...fields,
    },
    owner: { kind: 'one', name: 'test_user_1' },
    group: { kind: 'one', name: 'staff' },
    onlyName: null,
  }
}

let component: ReturnType<typeof mount> | null = null

async function render(answer: AttributesOverview): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  component = mount(ChangeAttributesDialog, {
    target,
    props: { read: () => Promise.resolve({ kind: 'read', overview: answer }), onConfirm: vi.fn(), onCancel: vi.fn() },
  })
  await tick()
  await tick()
  flushSync()
  return target
}

afterEach(() => {
  if (component) void unmount(component)
  component = null
  document.body.innerHTML = ''
})

describe('ChangeAttributesDialog a11y', () => {
  it('has no a11y violations with every section and a caution up', async () => {
    const target = await render(overview({}))
    // Owner: Execute off, so the lock-out caution shows too.
    target.querySelectorAll<HTMLInputElement>('[role="grid"] input[type="checkbox"]')[2]?.click()
    await tick()
    flushSync()
    await expectNoA11yViolations(target)
  })

  it('has no a11y violations when nothing can change', async () => {
    const target = await render(overview({ files: 0, folders: 0, unavailable: 'throughOsMount' }))
    await expectNoA11yViolations(target)
  })

  it('the permissions grid alone has no a11y violations', async () => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    component = mount(PermissionGrid, { target, props: { form: formFromOverview(overview({})), onCycle: vi.fn() } })
    await tick()
    await expectNoA11yViolations(target)
  })
})
