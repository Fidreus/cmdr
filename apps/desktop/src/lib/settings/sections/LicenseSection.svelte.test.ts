/**
 * Tier-3 tests for `LicenseSection.svelte`: a Personal install sees what its free license
 * covers and when it needs a commercial one, right above the two buttons; a licensed install
 * sees its own license facts and nothing that reads like an upsell.
 */

import { describe, it, expect, vi, beforeEach, onTestFinished } from 'vitest'
import { withPlatform } from '#lib/platform/test-platform.js'
import { mount, tick, unmount } from 'svelte'
import type { LicenseInfo, LicenseStatus, ManagedLicenseState, UpdateTerms } from '#lib/tauri-commands/index.js'

const { license } = vi.hoisted(() => ({
  license: {
    info: null as LicenseInfo | null,
    status: null as LicenseStatus | null,
    managed: null as ManagedLicenseState | null,
    terms: null as UpdateTerms | null,
    termsChanged: null as (() => void) | null,
    /** The section's listener for a changed organization license, while it's mounted. */
    changed: null as (() => void) | null,
  },
}))
vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getLicenseInfo: vi.fn(() => Promise.resolve(license.info)),
  getLicenseStatus: vi.fn(() => Promise.resolve(license.status)),
  getManagedLicenseState: vi.fn(() => Promise.resolve(license.managed)),
  onManagedLicenseChanged: vi.fn((handler: () => void) => {
    license.changed = handler
    return Promise.resolve(() => {
      license.changed = null
    })
  }),
  getUpdateTerms: vi.fn(() => Promise.resolve(license.terms)),
  chooseUpdates: vi.fn((choice: UpdateTerms['choice']) => {
    if (license.terms) license.terms = { ...license.terms, choice }
    return Promise.resolve()
  }),
  onUpdateTermsChanged: vi.fn((handler: () => void) => {
    license.termsChanged = handler
    return Promise.resolve(() => {
      license.termsChanged = null
    })
  }),
  validateLicenseWithServer: vi.fn(() => Promise.resolve(license.status)),
  openExternalUrl: vi.fn(() => Promise.resolve()),
  emitExecuteCommand: vi.fn(() => Promise.resolve()),
}))

import LicenseSection from './LicenseSection.svelte'
import { chooseUpdates, openExternalUrl, validateLicenseWithServer } from '#lib/tauri-commands/index.js'

async function mountSection(): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(LicenseSection, { target })
  await settled()
  return target
}

async function settled(): Promise<void> {
  for (let i = 0; i < 10; i++) await Promise.resolve()
  await tick()
}

function buttonLabels(target: HTMLElement): string[] {
  return Array.from(target.querySelectorAll('.actions button')).map((b) => b.textContent.trim())
}

describe('LicenseSection', () => {
  beforeEach(() => {
    license.managed = null
    license.terms = null
    license.info = null
    license.status = { type: 'personal', showCommercialReminder: false }
  })

  it('lists what Personal includes and when work needs a commercial license, above the two buttons', async () => {
    onTestFinished(withPlatform('macos'))
    const target = await mountSection()
    const items = Array.from(target.querySelectorAll('.included-list li')).map((li) => li.textContent.trim())
    expect(items).toEqual([
      'Every file manager feature',
      'All your own Macs, for your personal use',
      'Automatic updates',
      'Cmdr AI, free during the beta, on your own API key or on-device',
    ])
    expect(target.querySelector('.commercial-line')?.textContent).toContain('needs a commercial license')
    expect(buttonLabels(target)).toEqual(['Enter license key', 'Get a license'])
    target.remove()
  })

  it.each([
    ['windows', 'All your own PCs, for your personal use'],
    ['linux', 'All your own computers, for your personal use'],
  ] as const)('names the machines the way %s does', async (platform, line) => {
    onTestFinished(withPlatform(platform))
    const target = await mountSection()
    const items = Array.from(target.querySelectorAll('.included-list li')).map((li) => li.textContent.trim())
    expect(items[1]).toBe(line)
    target.remove()
  })

  it('sizes its buttons like the other Settings buttons', async () => {
    const target = await mountSection()
    const buttons = Array.from(target.querySelectorAll('.actions button'))
    expect(buttons.length).toBe(2)
    for (const button of buttons) expect(button.classList.contains('btn-mini')).toBe(true)
    target.remove()
  })

  const orgLicense: LicenseInfo = {
    email: '',
    transactionId: '',
    issuedAt: '2026-01-01T00:00:00Z',
    organizationName: 'Test Org',
    licenseType: 'commercial_perpetual',
    shortCode: null,
    expiresAt: null,
  }

  it('says the organization manages the license, and offers no way to change it', async () => {
    license.info = orgLicense
    license.status = {
      type: 'commercial',
      licenseType: 'commercial_perpetual',
      organizationName: 'Test Org',
      expiresAt: null,
    }
    license.managed = 'active'
    const target = await mountSection()
    expect(target.textContent).toContain('Managed by your organization')
    expect(target.textContent).toContain('Test Org')
    expect(target.querySelector('.managed-detail')).toBeNull()
    expect(target.querySelectorAll('button')).toHaveLength(0)
    target.remove()
  })

  it.each([
    ['notWorking', 'Your IT team can fix this.'],
    ['waitingForServer', 'once it can reach the license server'],
  ] as const)('says what a %s key means, with no upsell and nothing to press', async (state, words) => {
    license.managed = state
    const target = await mountSection()
    expect(target.textContent).toContain('Managed by your organization')
    expect(target.querySelector('.managed-detail')?.textContent).toContain(words)
    expect(target.querySelector('.included')).toBeNull()
    expect(target.querySelectorAll('button')).toHaveLength(0)
    target.remove()
  })

  it('follows the organization’s license while it is open, and stops when it closes', async () => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    const section = mount(LicenseSection, { target })
    await settled()
    expect(buttonLabels(target)).toEqual(['Enter license key', 'Get a license'])

    license.info = orgLicense
    license.managed = 'active'
    license.changed?.()
    await settled()
    expect(target.textContent).toContain('Managed by your organization')

    license.info = null
    license.managed = null
    license.changed?.()
    await settled()
    expect(buttonLabels(target)).toEqual(['Enter license key', 'Get a license'])

    await unmount(section)
    expect(license.changed).toBeNull()
    target.remove()
  })

  it('shows a licensed install its license, without the Personal list or the upsell line', async () => {
    license.info = {
      email: 'test_user_1@example.com',
      transactionId: 'txn_12345678',
      issuedAt: '2026-01-01T00:00:00Z',
      organizationName: null,
      licenseType: 'commercial_perpetual',
      shortCode: 'CMDR-AAAA-BBBB-CCCC',
      expiresAt: null,
    }
    license.status = {
      type: 'commercial',
      licenseType: 'commercial_perpetual',
      organizationName: null,
      expiresAt: null,
    }
    const target = await mountSection()
    expect(target.textContent).toContain('Commercial perpetual')
    expect(target.textContent).toContain('CMDR-AAAA-BBBB-CCCC')
    expect(target.querySelector('.included')).toBeNull()
    expect(target.querySelector('.commercial-line')).toBeNull()
    expect(buttonLabels(target)).toEqual(['Manage license key'])
    target.remove()
  })

  describe('until when updates are included', () => {
    const terms: UpdateTerms = {
      window: { kind: 'until', lastDay: '2027-10-21' },
      managed: false,
      hasEnded: false,
      coversRunningVersion: true,
      choice: null,
      startsNext: null,
    }
    const NOT_COVERED = 'This version of Cmdr came out after your updates ended'
    const RENEW = 'Renew your license'

    function radio(target: HTMLElement, value: string): HTMLInputElement {
      const input = target.querySelector<HTMLInputElement>(`input[value="${value}"]`)
      if (!input) throw new Error(`no ${value} option`)
      return input
    }

    function continueButton(target: HTMLElement): HTMLButtonElement | undefined {
      return Array.from(target.querySelectorAll('button')).find((b) => b.textContent.trim() === 'Continue')
    }

    beforeEach(() => {
      license.info = { ...orgLicense, organizationName: null }
      license.status = {
        type: 'commercial',
        licenseType: 'commercial_perpetual',
        organizationName: null,
        expiresAt: null,
      }
    })

    it.each([
      [{ kind: 'until', lastDay: '2027-10-21' }, 'Included until October 21, 2027'],
      [{ kind: 'forever' }, 'Included forever'],
      [{ kind: 'unknown' }, null],
    ] as const)('says it for %o, and asks nothing while no version is past it', async (window, words) => {
      license.terms = { ...terms, window }
      const target = await mountSection()
      if (words === null) expect(target.textContent).not.toContain('Included')
      else expect(target.textContent).toContain(words)
      expect(target.querySelector('.updates-ended')).toBeNull()
      expect(target.textContent).not.toContain(RENEW)
      target.remove()
    })

    it('offers both choices once updates ended, switches either way, and links the renewal', async () => {
      license.terms = { ...terms, hasEnded: true }
      const target = await mountSection()
      expect(target.textContent).toContain('your commercial license stays valid for this version, for good')
      expect(target.textContent).not.toContain(NOT_COVERED)
      expect(target.querySelectorAll('input:checked')).toHaveLength(0)

      for (const choice of ['stayOnVersion', 'personalUse', 'stayOnVersion']) {
        radio(target, choice).click()
        if (choice === 'personalUse') {
          await vi.waitFor(() => {
            expect(continueButton(target)).toBeDefined()
          })
          continueButton(target)?.click()
        }
        await vi.waitFor(() => {
          expect(vi.mocked(chooseUpdates)).toHaveBeenLastCalledWith(choice)
          expect(radio(target, choice).checked).toBe(true)
        })
      }

      Array.from(target.querySelectorAll('a'))
        .find((a) => a.textContent === RENEW)
        ?.click()
      expect(openExternalUrl).toHaveBeenCalledWith('https://getcmdr.com/renew')
      target.remove()
    })

    it('gives up the license for new versions only on Continue, since a stray arrow key picks a radio too', async () => {
      license.terms = { ...terms, hasEnded: true, choice: 'stayOnVersion' }
      vi.mocked(chooseUpdates).mockClear()
      const target = await mountSection()

      radio(target, 'personalUse').click()
      await vi.waitFor(() => {
        expect(continueButton(target)).toBeDefined()
      })
      expect(chooseUpdates).not.toHaveBeenCalled()

      // Back before Continue: they stay, and nothing was ever said to the updater.
      radio(target, 'stayOnVersion').click()
      await vi.waitFor(() => {
        expect(continueButton(target)).toBeUndefined()
        expect(radio(target, 'stayOnVersion').checked).toBe(true)
      })
      expect(chooseUpdates).not.toHaveBeenCalled()
      target.remove()
    })

    it('hands focus back to the picked option on Continue, since the button goes away', async () => {
      license.terms = { ...terms, hasEnded: true }
      const target = await mountSection()
      radio(target, 'personalUse').click()
      await vi.waitFor(() => {
        expect(continueButton(target)).toBeDefined()
      })
      continueButton(target)?.focus()
      continueButton(target)?.click()
      await vi.waitFor(() => {
        expect(continueButton(target)).toBeUndefined()
        expect(document.activeElement).toBe(radio(target, 'personalUse'))
      })
      target.remove()
    })

    it('asks the server about a renewal when it opens after updates ended, and only then', async () => {
      vi.mocked(validateLicenseWithServer).mockClear()
      license.terms = terms
      const covered = await mountSection()
      expect(validateLicenseWithServer).not.toHaveBeenCalled()
      covered.remove()

      license.terms = { ...terms, hasEnded: true }
      vi.mocked(validateLicenseWithServer).mockRejectedValueOnce(new Error('offline'))
      const target = await mountSection()
      // No id: it's about the license in force, and the backend decides whether it's too soon to ask again.
      expect(validateLicenseWithServer).toHaveBeenCalledExactlyOnceWith()
      expect(target.querySelector('.updates-ended')).not.toBeNull()
      target.remove()
    })

    it('is honest when the version that runs, or the next one, is already past the end', async () => {
      license.status = { type: 'personal', showCommercialReminder: false }
      license.terms = {
        ...terms,
        hasEnded: true,
        coversRunningVersion: false,
        choice: 'stayOnVersion',
        startsNext: '0.71.0',
      }
      const target = await mountSection()
      expect(target.textContent).toContain(NOT_COVERED)
      expect(target.textContent).toContain('Cmdr 0.71.0 is already installed and starts the next time you open Cmdr.')
      expect(target.textContent).toContain('Your commercial license doesn’t include this version')
      expect(target.textContent).not.toContain('stays valid for this version')
      expect(target.querySelector('.included')).toBeNull()
      target.remove()
    })

    it('points to IT, with no renewal link, when the organization manages the license', async () => {
      license.managed = 'active'
      license.terms = { ...terms, managed: true, hasEnded: true }
      const target = await mountSection()
      expect(target.textContent).toContain('only your IT team can renew it')
      expect(target.textContent).not.toContain(RENEW)
      expect(target.querySelector('a')).toBeNull()
      target.remove()
    })

    it('follows a renewal while it is open', async () => {
      license.terms = { ...terms, hasEnded: true, choice: 'personalUse' }
      const target = await mountSection()
      expect(target.querySelector('.updates-ended')).not.toBeNull()

      license.terms = { ...terms, window: { kind: 'until', lastDay: '2028-10-21' } }
      license.termsChanged?.()
      await settled()

      expect(target.textContent).toContain('Included until October 21, 2028')
      expect(target.querySelector('.updates-ended')).toBeNull()
      target.remove()
    })
  })
})
