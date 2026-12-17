/**
 * The rendered Change attributes dialog: what it shows for a selection, the controlled tri-state
 * boxes (a click on a mixed box cycles back to mixed), the roving permissions grid, the octal
 * field, what Change sends, and the read's lifecycle (spinner, cancel on close).
 */

import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushSync, mount, tick, unmount } from 'svelte'
import type { AttributeChangeRequest, AttributesOverview, AttributesSummary } from '#lib/ipc/bindings.js'

const cancelAttributesSummary = vi.fn((_requestId: string) => Promise.resolve())

vi.mock('#lib/tauri-commands/index.js', () => ({
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  cancelAttributesSummary: (requestId: string) => cancelAttributesSummary(requestId),
}))

import ChangeAttributesDialog from './ChangeAttributesDialog.svelte'
import type { OverviewAnswer } from './overview-read'

function overview(fields: Partial<AttributesSummary> = {}, onlyName: string | null = null): AttributesOverview {
  return {
    attributes: {
      unavailable: null,
      files: 2,
      folders: 0,
      links: 0,
      unreadable: 0,
      leftOut: 0,
      leftOutReason: null,
      canChangeMode: true,
      canChangeLocked: true,
      canChangeHidden: true,
      canChangeDos: false,
      modeOn: 0o600,
      modeMixed: 0o044,
      locked: 'off',
      hidden: 'off',
      dosReadOnly: null,
      dosHidden: 'off',
      dosSystem: 'off',
      dosArchive: 'off',
      anyHasAcl: false,
      anySystemLocked: false,
      homeFolder: null,
      ...fields,
    },
    owner: { kind: 'one', name: 'test_user_1' },
    group: { kind: 'mixed' },
    onlyName,
  }
}

let component: ReturnType<typeof mount> | null = null

async function render(answer: OverviewAnswer | Promise<OverviewAnswer>, prefill?: AttributeChangeRequest) {
  const onConfirm = vi.fn()
  const onCancel = vi.fn()
  const target = document.createElement('div')
  document.body.appendChild(target)
  const read = vi.fn(() => Promise.resolve(answer))
  component = mount(ChangeAttributesDialog, { target, props: { read, prefill, onConfirm, onCancel } })
  await tick()
  await tick()
  flushSync()
  return { target, onConfirm, onCancel, read }
}

afterEach(() => {
  if (component) void unmount(component)
  component = null
  document.body.innerHTML = ''
  cancelAttributesSummary.mockClear()
})

const boxes = (target: HTMLElement) => [
  ...target.querySelectorAll<HTMLInputElement>('[role="grid"] input[type="checkbox"]'),
]
const controlOf = (input: HTMLInputElement) => input.closest('.checkbox-root')?.querySelector('.checkbox-control')
const stateOf = (input: HTMLInputElement) => controlOf(input)?.getAttribute('data-state')
const changeButton = (target: HTMLElement) =>
  [...target.querySelectorAll<HTMLButtonElement>('.modal-footer button')].find((b) => b.textContent.trim() === 'Change')

async function click(input: HTMLInputElement) {
  input.click()
  await tick()
  flushSync()
}

describe('the Change attributes dialog', () => {
  it('shows the selection, its owner and group, and the readouts', async () => {
    const { target } = await render({ kind: 'read', overview: overview() })
    expect(target.textContent).toContain('2 files')
    expect(target.textContent).toContain('Owner: test_user_1 · Group: mixed')
    expect(target.querySelector<HTMLInputElement>('#change-attributes-octal')?.value).toBe('6??')
    expect(target.querySelector('.symbolic')?.textContent).toBe('rw-?--?--')
  })

  it('cycles a mixed box through on and off back to mixed, sending nothing at the end', async () => {
    const { target, onConfirm } = await render({ kind: 'read', overview: overview() })
    const groupRead = boxes(target)[3]
    expect(stateOf(groupRead)).toBe('indeterminate')
    await click(groupRead)
    expect(stateOf(groupRead)).toBe('checked')
    await click(groupRead)
    expect(stateOf(groupRead)).toBe('unchecked')
    await click(groupRead)
    expect(stateOf(groupRead)).toBe('indeterminate')
    expect(changeButton(target)?.disabled).toBe(true)
    expect(onConfirm).not.toHaveBeenCalled()
  })

  it('opens on a tool’s prefill: those boxes set, Change ready, and only they sent', async () => {
    const prefill: AttributeChangeRequest = {
      modeOn: 0o100,
      modeOff: 0o040,
      flagsOn: [],
      flagsOff: [],
      dosOn: [],
      dosOff: [],
      smartExecute: false,
      inside: null,
    }
    const { target, onConfirm } = await render({ kind: 'read', overview: overview() }, prefill)
    expect(stateOf(boxes(target)[2])).toBe('checked') // Owner: Execute
    expect(stateOf(boxes(target)[3])).toBe('unchecked') // Group: Read, was mixed
    expect(stateOf(boxes(target)[6])).toBe('indeterminate') // Others: Read, untouched
    changeButton(target)?.click()
    expect(onConfirm).toHaveBeenCalledWith(expect.objectContaining({ modeOn: 0o100, modeOff: 0o040 }))
  })

  it('sends only the touched bits on Change', async () => {
    const { target, onConfirm } = await render({ kind: 'read', overview: overview() })
    await click(boxes(target)[1]) // Owner: Write, on → off
    changeButton(target)?.click()
    expect(onConfirm).toHaveBeenCalledWith(expect.objectContaining({ modeOn: 0, modeOff: 0o200, inside: null }))
  })

  it('takes a typed octal mode, and keeps the boxes on a partial one', async () => {
    const { target } = await render({ kind: 'read', overview: overview() })
    const field = target.querySelector<HTMLInputElement>('#change-attributes-octal')
    if (!field) throw new Error('no octal field')
    field.value = '7'
    field.dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    expect(stateOf(boxes(target)[3])).toBe('indeterminate')
    field.value = '755'
    field.dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    expect(target.querySelector('.symbolic')?.textContent).toBe('rwxr-xr-x')
    expect(stateOf(boxes(target)[3])).toBe('checked')
  })

  it('makes the grid one Tab stop and moves through it with the arrows', async () => {
    const { target } = await render({ kind: 'read', overview: overview() })
    const all = boxes(target)
    expect(all.filter((b) => b.tabIndex === 0)).toHaveLength(1)
    all[0].focus()
    all[0].dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true }))
    flushSync()
    expect(document.activeElement).toBe(all[1])
    all[1].dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }))
    flushSync()
    expect(document.activeElement).toBe(all[4])
    expect(all[4].tabIndex).toBe(0)
    expect(all[0].tabIndex).toBe(-1)
  })

  it('names every grid box by its row and column', async () => {
    const { target } = await render({ kind: 'read', overview: overview() })
    expect(boxes(target).map((b) => b.getAttribute('aria-label'))).toEqual([
      'Owner: Read',
      'Owner: Write',
      'Owner: Execute',
      'Group: Read',
      'Group: Write',
      'Group: Execute',
      'Others: Read',
      'Others: Write',
      'Others: Execute',
    ])
  })

  it('warns before a change locks the owner out of folders', async () => {
    const { target } = await render({ kind: 'read', overview: overview({ folders: 1, modeOn: 0o755, modeMixed: 0 }) })
    expect(target.querySelector('.caution')).toBeNull()
    await click(boxes(target)[2]) // Owner: Execute off
    expect(target.querySelector('.caution')?.textContent).toContain('locks you out')
  })

  it('says why nothing can change, with Close alone', async () => {
    const { target } = await render({
      kind: 'read',
      overview: overview({ files: 0, unavailable: 'noPermissionsOnThisFilesystem' }),
    })
    expect(target.textContent).toContain('doesn’t keep permissions')
    expect([...target.querySelectorAll('.modal-footer button')].map((b) => b.textContent.trim())).toEqual(['Close'])
  })

  it('offers Hidden alone on a FAT or exFAT stick on macOS, and sends only that flag', async () => {
    const { target, onConfirm } = await render({
      kind: 'read',
      overview: overview({ folders: 1, canChangeMode: false, canChangeLocked: false, hidden: 'mixed' }),
    })
    expect(boxes(target)).toHaveLength(0)
    expect(target.querySelector('#change-attributes-octal')).toBeNull()
    expect(target.textContent).not.toContain('Owner:')
    const labels = [...target.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')].map((input) =>
      input.closest('.checkbox-root')?.textContent.trim(),
    )
    expect(labels).toEqual(['Hidden', 'Also change what’s inside'])
    const hidden = [...target.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')][0]
    await click(hidden)
    changeButton(target)?.click()
    expect(onConfirm).toHaveBeenCalledWith(
      expect.objectContaining({ modeOn: 0, modeOff: 0, flagsOn: ['hidden'], flagsOff: [], smartExecute: false }),
    )
  })

  it('disables Read-only when only folders are selected', async () => {
    const { target } = await render({
      kind: 'read',
      overview: overview({
        files: 0,
        folders: 2,
        canChangeMode: false,
        canChangeLocked: false,
        canChangeHidden: false,
        canChangeDos: true,
        dosReadOnly: null,
      }),
    })
    const readOnly = [...target.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')].find(
      (input) => input.closest('.checkbox-root')?.textContent.trim() === 'Read-only',
    )
    expect(readOnly?.disabled).toBe(true)
    expect(target.textContent).toContain('only folders are selected')
  })

  it('says it couldn’t read when the read throws, instead of spinning forever', async () => {
    const { target } = await render(Promise.reject(new Error('bridge gone')))
    await tick()
    expect(target.textContent).toContain('couldn’t read these items’ attributes')
  })

  it('cancels a read still running when it closes', async () => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    const read = vi.fn(() => new Promise<OverviewAnswer>(() => {}))
    component = mount(ChangeAttributesDialog, { target, props: { read, onConfirm: vi.fn(), onCancel: vi.fn() } })
    await tick()
    expect(target.textContent).toContain('Reading the attributes…')
    const requestId = (read.mock.calls[0] as unknown as [string])[0]
    await unmount(component)
    component = null
    expect(cancelAttributesSummary).toHaveBeenCalledWith(requestId)
  })
})
