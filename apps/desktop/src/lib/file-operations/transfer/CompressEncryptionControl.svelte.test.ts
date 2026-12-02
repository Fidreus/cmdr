/**
 * The Compress dialog's "Protect with a password" section: hidden until ticked,
 * two masked fields with one reveal toggle, a mismatch hint, and a clean slate
 * when it's unticked again. The values live in the PARENT (bound in), so the
 * harness here owns them the way `TransferDialog` does.
 */

import { describe, it, expect, afterEach, vi } from 'vitest'
import { flushSync, mount, tick, unmount } from 'svelte'
import CompressEncryptionControl from './CompressEncryptionControl.svelte'

const toolRaised = vi.hoisted(() => ({ value: false }))
vi.mock('#lib/ui/tool-raised.js', () => ({ mayBeToolRaised: () => toolRaised.value }))

interface Values {
  enabled: boolean
  password: string
  confirm: string
  revealed?: boolean
}

const cleanups: (() => void)[] = []
afterEach(() => {
  for (const fn of cleanups.splice(0)) fn()
  toolRaised.value = false
})

function mountControl(initial: Partial<Values> = {}, onSubmit?: () => void) {
  const target = document.createElement('div')
  document.body.appendChild(target)
  const values: Values = $state({ enabled: false, password: '', confirm: '', ...initial })
  const component = mount(CompressEncryptionControl, {
    target,
    props: {
      get enabled() {
        return values.enabled
      },
      set enabled(v: boolean) {
        values.enabled = v
      },
      get password() {
        return values.password
      },
      set password(v: string) {
        values.password = v
      },
      get confirm() {
        return values.confirm
      },
      set confirm(v: string) {
        values.confirm = v
      },
      get revealed() {
        return values.revealed ?? false
      },
      set revealed(v: boolean) {
        values.revealed = v
      },
      onSubmit,
    },
  })
  cleanups.push(() => {
    void unmount(component)
    target.remove()
  })
  return { target, values }
}

function fields(target: HTMLElement): HTMLInputElement[] {
  return Array.from(target.querySelectorAll<HTMLInputElement>('input.text-field-control'))
}

async function tickBox(target: HTMLElement): Promise<void> {
  await tick() // Ark wires the box up one tick after mount
  const box = target.querySelector<HTMLInputElement>('input[type="checkbox"]')
  if (!box) throw new Error('checkbox not rendered')
  box.click()
  // Ark's checkbox settles through its own state machine, a few microtasks after the click.
  await new Promise((r) => setTimeout(r, 0))
  await tick()
}

async function type(input: HTMLInputElement, text: string): Promise<void> {
  input.value = text
  input.dispatchEvent(new Event('input', { bubbles: true }))
  await tick()
}

describe('CompressEncryptionControl', () => {
  it('shows only the unticked box, with no fields, by default', async () => {
    const { target } = mountControl()
    await tick()
    expect(target.textContent).toContain('Protect with a password')
    expect(target.querySelector<HTMLInputElement>('input[type="checkbox"]')?.checked).toBe(false)
    expect(fields(target)).toHaveLength(0)
  })

  it('reveals two masked, non-autofilling fields when ticked', async () => {
    const { target, values } = mountControl()
    await tickBox(target)
    expect(values.enabled).toBe(true)
    const [password, confirm] = fields(target)
    expect(fields(target)).toHaveLength(2)
    expect(password.type).toBe('password')
    expect(confirm.type).toBe('password')
    expect(password.getAttribute('aria-label')).toBe('Password')
    expect(confirm.getAttribute('aria-label')).toBe('Confirm password')
    for (const input of [password, confirm]) {
      expect(input.getAttribute('autocomplete')).toBe('new-password')
      expect(input.getAttribute('spellcheck')).toBe('false')
      expect(input.getAttribute('autocapitalize')).toBe('off')
    }
  })

  it('says the passwords differ only once both fields have text and disagree', async () => {
    const { target } = mountControl({ enabled: true })
    await tick()
    const [password, confirm] = fields(target)

    // The live region exists BEFORE the hint does, so a screen reader announces it.
    const status = target.querySelector('.password-block > [role="status"]')
    expect(status).not.toBeNull()

    await type(password, 'one-secret')
    expect(target.querySelector('.mismatch')).toBeNull()

    await type(confirm, 'one-secre')
    expect(target.querySelector('.password-block > [role="status"]')).toBe(status)
    const hint = target.querySelector('.mismatch')
    expect(hint?.parentElement).toBe(status)
    expect(hint?.textContent.trim()).toBe('The passwords don’t match yet.')
    expect(confirm.getAttribute('aria-invalid')).toBe('true')
    expect(confirm.getAttribute('aria-describedby')).toBe(hint?.id)

    await type(confirm, 'one-secret')
    expect(target.querySelector('.mismatch')).toBeNull()
  })

  it('showing the password drops the confirmation field, and hiding it asks for one afresh', async () => {
    const { target, values } = mountControl({ enabled: true, password: 'a', confirm: 'a' })
    await tick()
    const toggle = target.querySelector<HTMLButtonElement>('button.reveal-toggle')
    if (!toggle) throw new Error('reveal toggle not rendered')
    expect(toggle.getAttribute('aria-label')).toBe('Show value')

    toggle.click()
    await tick()
    // A visible password needs no second typing: one field, as plain text.
    expect(fields(target).map((f) => f.type)).toEqual(['text'])
    expect(target.querySelector('button.reveal-toggle')?.getAttribute('aria-label')).toBe('Hide value')
    expect(values.confirm).toBe('')
    expect(values.revealed).toBe(true)

    target.querySelector<HTMLButtonElement>('button.reveal-toggle')?.click()
    await tick()
    expect(fields(target).map((f) => f.type)).toEqual(['password', 'password'])
    expect(fields(target)[1].value).toBe('')
    expect(values.revealed).toBe(false)
  })

  it('shows no mismatch hint while the password is shown', async () => {
    const { target } = mountControl({ enabled: true, password: 'one', confirm: 'two', revealed: true })
    await tick()
    expect(target.querySelector('.mismatch')).toBeNull()
  })

  it('unticking clears both fields and masks them again', async () => {
    const { target, values } = mountControl({ enabled: true, password: 'one-secret', confirm: 'one-secret' })
    await tick()
    target.querySelector<HTMLButtonElement>('button.reveal-toggle')?.click()
    await tick()

    await tickBox(target)

    expect(values).toMatchObject({ enabled: false, password: '', confirm: '' })
    expect(fields(target)).toHaveLength(0)

    await tickBox(target)
    expect(fields(target).map((f) => f.type)).toEqual(['password', 'password'])
    expect(fields(target).map((f) => f.value)).toEqual(['', ''])
  })

  it('focuses the password field when ticked, unless a tool may be typing', async () => {
    const first = mountControl()
    await tickBox(first.target)
    await new Promise((r) => setTimeout(r, 0))
    expect(document.activeElement).toBe(fields(first.target)[0])
    cleanups.pop()?.()

    toolRaised.value = true
    const second = mountControl()
    await tickBox(second.target)
    await new Promise((r) => setTimeout(r, 0))
    expect(document.activeElement).not.toBe(fields(second.target)[0])
  })

  it('Enter in a field asks the dialog to confirm and goes no further', async () => {
    const onSubmit = vi.fn()
    const outer = vi.fn()
    const { target } = mountControl({ enabled: true }, onSubmit)
    document.body.addEventListener('keydown', outer)
    cleanups.push(() => {
      document.body.removeEventListener('keydown', outer)
    })
    await tick()

    const event = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })
    fields(target)[0].dispatchEvent(event)
    flushSync()

    expect(onSubmit).toHaveBeenCalledOnce()
    expect(event.defaultPrevented).toBe(true)
    expect(outer).not.toHaveBeenCalled()
  })
})
