/**
 * Tests for the OS-mount fallback notice's body: it names the share, its button
 * runs the ONE shared upgrade flow, and the notice retires itself exactly when it
 * has nothing left to say.
 */
import { describe, it, expect, vi, beforeEach, onTestFinished } from 'vitest'
import { withCapabilities, withPlatform } from '#lib/platform/test-platform.js'
import { mount, flushSync } from 'svelte'
import type { DirectConnectOutcome } from './direct-connect'
import type { CredentialsNeededReason, DirectConnectionSwitch } from '#lib/ipc/bindings.js'

const { connectDirectly } = vi.hoisted(() => ({
  connectDirectly: vi.fn<(target: { volumeId: string; shareName: string }) => Promise<DirectConnectOutcome>>(),
}))
vi.mock('./direct-connect', () => ({ connectDirectly }))

const { dismissToast } = vi.hoisted(() => ({ dismissToast: vi.fn() }))
vi.mock('#lib/ui/toast/index.js', () => ({ dismissToast }))

const { openLocalNetworkSettings, setSmbDirectConnectionEnabled } = vi.hoisted(() => ({
  openLocalNetworkSettings: vi.fn<() => Promise<void>>(() => Promise.resolve()),
  setSmbDirectConnectionEnabled: vi.fn<(volumeId: string, enabled: boolean) => Promise<DirectConnectionSwitch>>(),
}))
vi.mock('#lib/tauri-commands/index.js', () => ({ openLocalNetworkSettings, setSmbDirectConnectionEnabled }))

import { systemStrings } from '#lib/system-strings.svelte.js'

import SmbOsMountFallbackToastContent from './SmbOsMountFallbackToastContent.svelte'

const DONT_SHOW_AGAIN = 'Don’t show again for this share'

function render(signIn?: CredentialsNeededReason) {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(SmbOsMountFallbackToastContent, {
    target,
    props: {
      toastId: 'smb-os-mount:smb-archive',
      volumeId: 'smb-archive',
      share: 'archive',
      retryable: true,
      ...(signIn ? { signIn } : {}),
    },
  })
  flushSync()
  const buttons = [...target.querySelectorAll('button')]
  // The primary action sits last (macOS order), and the dismissive one first.
  const button = buttons.at(-1)
  const dontShowAgain = buttons.find((b) => b.textContent === DONT_SHOW_AGAIN)
  if (!button || !dontShowAgain) throw new Error('the notice is missing a button')
  return { target, button, dontShowAgain }
}

beforeEach(() => {
  connectDirectly.mockReset()
  connectDirectly.mockResolvedValue('connected')
  dismissToast.mockClear()
  setSmbDirectConnectionEnabled.mockReset()
  setSmbDirectConnectionEnabled.mockResolvedValue('saved')
})

describe('SmbOsMountFallbackToastContent', () => {
  it('names the share, so the user knows which one went slow', () => {
    const { target } = render()

    expect(target.textContent).toContain('archive')
  })

  it('sets the share name apart, because it is the one word the sentence is about', () => {
    const { target } = render()

    expect(target.querySelector('strong')?.textContent).toBe('archive')
  })

  it('reuses the shared upgrade flow rather than a second way to connect, naming the share for its answer', async () => {
    const { button } = render()

    button.click()
    await vi.waitFor(() => {
      expect(connectDirectly).toHaveBeenCalledWith({ volumeId: 'smb-archive', shareName: 'archive' })
    })
  })

  it('retires the notice once the share is direct', async () => {
    const { button } = render()

    button.click()
    await vi.waitFor(() => {
      expect(dismissToast).toHaveBeenCalledWith('smb-os-mount:smb-archive')
    })
  })

  it('retires the notice when the credential form takes over, so it does not shadow the form', async () => {
    connectDirectly.mockResolvedValue('askingForCredentials')
    const { button } = render()

    button.click()
    await vi.waitFor(() => {
      expect(dismissToast).toHaveBeenCalledWith('smb-os-mount:smb-archive')
    })
  })

  it('retires the notice when the share is gone, because no retry can bring it back', async () => {
    connectDirectly.mockResolvedValue('gone')
    const { button } = render()

    button.click()
    await vi.waitFor(() => {
      expect(dismissToast).toHaveBeenCalledWith('smb-os-mount:smb-archive')
    })
  })

  it('stays up when the retry lands right back on the OS mount, so the button can be pressed again', async () => {
    connectDirectly.mockResolvedValue('stillOnOsMount')
    const { button } = render()

    button.click()
    await vi.waitFor(() => {
      expect(connectDirectly).toHaveBeenCalled()
    })
    flushSync()

    expect(dismissToast).not.toHaveBeenCalled()
    expect(button.disabled).toBe(false)
  })

  it('says what to switch when this Mac is what blocked the connection, and still offers the retry', async () => {
    // ERR-XGS9X: switching the Local Network permission off and on fixed it at
    // once, so the retry is worth keeping right beside the way to that switch.
    onTestFinished(withPlatform('macos'))
    onTestFinished(withCapabilities('localNetworkPermission'))
    const target = document.createElement('div')
    document.body.appendChild(target)
    mount(SmbOsMountFallbackToastContent, {
      target,
      props: {
        toastId: 'smb-os-mount:smb-test_user_6',
        volumeId: 'smb-test_user_6',
        share: 'Test_user_6',
        retryable: true,
        blockedServer: 'Mars',
      },
    })
    flushSync()

    expect(target.textContent).toContain('Mars')
    expect(target.textContent).toContain(systemStrings.localNetwork)
    const buttons = [...target.querySelectorAll('button')]
    const openSettings = buttons.find((b) => b.textContent.includes(systemStrings.localNetwork))
    const retry = buttons.find((b) => b !== openSettings && b.textContent !== DONT_SHOW_AGAIN)
    if (!openSettings || !retry) throw new Error('expected both the settings button and the retry')

    openSettings.click()
    expect(openLocalNetworkSettings).toHaveBeenCalledOnce()
    retry.click()
    await vi.waitFor(() => {
      expect(connectDirectly).toHaveBeenCalledWith({ volumeId: 'smb-test_user_6', shareName: 'Test_user_6' })
    })
  })

  it('names the firewall and offers only the retry where the OS has no Local Network permission', () => {
    // Linux (the test default) and Windows: the machine can still block the route,
    // but there's no permission to switch and no pane to open.
    const target = document.createElement('div')
    document.body.appendChild(target)
    mount(SmbOsMountFallbackToastContent, {
      target,
      props: {
        toastId: 'smb-os-mount:smb-test_user_6',
        volumeId: 'smb-test_user_6',
        share: 'Test_user_6',
        retryable: true,
        blockedServer: 'Mars',
      },
    })
    flushSync()

    expect(target.textContent).toContain('Mars')
    expect(target.textContent).toContain('firewall')
    expect(target.textContent).not.toContain('this Mac')
    expect(target.textContent).not.toContain(systemStrings.localNetwork)
    // The retry, and the way to stop being told.
    expect([...target.querySelectorAll('button')].map((b) => b.textContent)).toEqual([
      DONT_SHOW_AGAIN,
      'Try connecting directly',
    ])
    expect(openLocalNetworkSettings).not.toHaveBeenCalled()
  })

  it('ignores a second press while the first attempt is still running', () => {
    let settle: (outcome: DirectConnectOutcome) => void = () => {}
    connectDirectly.mockReturnValue(
      new Promise<DirectConnectOutcome>((resolve) => {
        settle = resolve
      }),
    )
    const { button } = render()

    button.click()
    flushSync()
    button.click()
    flushSync()

    expect(connectDirectly).toHaveBeenCalledTimes(1)
    settle('connected')
  })

  describe('a share that needs an account', () => {
    // A guest refused at sign-in used to read "Couldn’t directly connect… try again",
    // and pressing it led to the sign-in sheet anyway. Now the notice says so up front.
    it('says signing in connects directly, and its button reads "Sign in"', () => {
      const { target, button } = render('noCredential')

      expect(target.textContent).toContain('needs an account')
      expect(target.textContent).toContain('Sign in to connect directly.')
      expect(target.querySelector('strong')?.textContent).toBe('archive')
      expect(button.textContent).toBe('Sign in')
    })

    it('says the saved password didn’t work when the server turned it down', () => {
      const { target } = render('credentialRejected')

      expect(target.textContent).toContain('The saved password for archive didn’t work')
      expect(target.textContent).not.toContain('needs an account')
    })

    it('points at another account when the saved one signed in but may not open the share', () => {
      const { target } = render('accountNotPermitted')

      expect(target.textContent).toContain('isn’t allowed to open it')
      expect(target.textContent).not.toContain('password')
    })

    it('signs in through the same shared flow as the retry', async () => {
      connectDirectly.mockResolvedValue('askingForCredentials')
      const { button } = render('noCredential')

      button.click()
      await vi.waitFor(() => {
        expect(connectDirectly).toHaveBeenCalledWith({ volumeId: 'smb-archive', shareName: 'archive' })
        expect(dismissToast).toHaveBeenCalledWith('smb-os-mount:smb-archive')
      })
    })
  })

  describe('"Don’t show again for this share"', () => {
    it('switches the share’s direct connection off, which retires the notice', async () => {
      const { dontShowAgain } = render()

      dontShowAgain.click()
      await vi.waitFor(() => {
        expect(setSmbDirectConnectionEnabled).toHaveBeenCalledWith('smb-archive', false)
        expect(dismissToast).toHaveBeenCalledWith('smb-os-mount:smb-archive')
      })
      expect(connectDirectly).not.toHaveBeenCalled()
    })

    it('is offered on the sign-in notice too', () => {
      const { dontShowAgain } = render('noCredential')

      expect(dontShowAgain).toBeDefined()
    })

    it('retires the notice when the share is already gone, since there is nothing left to switch', async () => {
      setSmbDirectConnectionEnabled.mockResolvedValue('notAnSmbShare')
      const { dontShowAgain } = render()

      dontShowAgain.click()
      await vi.waitFor(() => {
        expect(dismissToast).toHaveBeenCalledWith('smb-os-mount:smb-archive')
      })
    })

    it('stays up when the choice couldn’t be saved, so the press can be made again', async () => {
      setSmbDirectConnectionEnabled.mockResolvedValue('mountNotResponding')
      const { dontShowAgain } = render()

      dontShowAgain.click()
      await vi.waitFor(() => {
        expect(setSmbDirectConnectionEnabled).toHaveBeenCalled()
      })
      flushSync()

      expect(dismissToast).not.toHaveBeenCalled()
      expect(dontShowAgain.disabled).toBe(false)
    })

    it('isn’t offered where no retry is: a notice with nothing to try has nothing to stop', () => {
      const target = document.createElement('div')
      document.body.appendChild(target)
      mount(SmbOsMountFallbackToastContent, {
        target,
        props: { toastId: 'smb-os-mount:smb-gone', volumeId: 'smb-gone', share: 'gone', retryable: false },
      })
      flushSync()

      expect(target.querySelectorAll('button')).toHaveLength(0)
    })
  })
})
