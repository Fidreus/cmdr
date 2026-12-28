import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('#lib/tauri-commands/index.js', () => ({
  getLicenseStatus: vi.fn(),
  getManagedLicenseState: vi.fn(() => Promise.resolve(null)),
  getUpdateTerms: vi.fn(() => Promise.resolve(null)),
  onManagedLicenseChanged: vi.fn(),
  onUpdateTermsChanged: vi.fn(() => Promise.resolve(() => {})),
  needsLicenseValidation: vi.fn(() => Promise.resolve(false)),
  hasLicenseBeenValidated: vi.fn(() => Promise.resolve(true)),
  validateLicenseWithServer: vi.fn(),
}))
vi.mock('#lib/commands/command-registry.js', () => ({ updateLicenseCommandName: vi.fn() }))

import { updateLicenseCommandName } from '#lib/commands/command-registry.js'
import {
  getLicenseStatus,
  getManagedLicenseState,
  getUpdateTerms,
  onManagedLicenseChanged,
  onUpdateTermsChanged,
  type LicenseStatus,
  type UpdateTerms,
} from '#lib/tauri-commands/index.js'
import { createLicensingDialogs } from './licensing-dialogs.svelte'
import { resetForTesting, setCachedStatus } from './licensing-store.svelte'

const commercial: LicenseStatus = {
  type: 'commercial',
  licenseType: 'commercial_subscription',
  organizationName: 'Test Corp',
  expiresAt: '2027-01-10',
}

async function launchedWith(status: LicenseStatus) {
  vi.mocked(getLicenseStatus).mockResolvedValue(status)
  const dialogs = createLicensingDialogs()
  await dialogs.load()
  return dialogs
}

describe('licensing dialogs', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    resetForTesting()
  })

  it('opens the expiration popup with what expired, and closes it', async () => {
    const dialogs = await launchedWith({
      type: 'expired',
      organizationName: 'Former Corp',
      expiredAt: '2026-01-01',
      showModal: true,
    })
    expect(dialogs.showExpired).toBe(true)
    expect(dialogs.startupModalOpen).toBe(true)
    expect(dialogs.expiredOrgName).toBe('Former Corp')
    expect(dialogs.expiredAt).toBe('2026-01-01')
    expect(dialogs.isPersonalUse).toBe(true)

    dialogs.closeExpired()
    expect(dialogs.startupModalOpen).toBe(false)
  })

  it('opens the reminder for a personal user when it is due, and closes it', async () => {
    const dialogs = await launchedWith({ type: 'personal', showCommercialReminder: true })
    expect(dialogs.showCommercialReminder).toBe(true)
    expect(updateLicenseCommandName).toHaveBeenCalledExactlyOnceWith(false)

    dialogs.closeCommercialReminder()
    expect(dialogs.startupModalOpen).toBe(false)
  })

  it('opens nothing for a commercial license, and drops "personal use" from the title', async () => {
    const dialogs = await launchedWith(commercial)
    expect(dialogs.startupModalOpen).toBe(false)
    expect(dialogs.isPersonalUse).toBe(false)
  })

  it('opens nothing when the status can not be read', async () => {
    vi.mocked(getLicenseStatus).mockRejectedValue(new Error('no backend'))
    const dialogs = createLicensingDialogs()
    await dialogs.load()
    expect(dialogs.startupModalOpen).toBe(false)
    expect(dialogs.isPersonalUse).toBe(false)
  })

  it('follows the organization’s license as it comes and goes, and opens nothing for it', async () => {
    let changed = () => {}
    const unlisten = vi.fn()
    vi.mocked(onManagedLicenseChanged).mockImplementation((handler) => {
      changed = handler
      return Promise.resolve(unlisten)
    })
    const dialogs = await launchedWith({ type: 'personal', showCommercialReminder: false })
    const stopFollowing = await dialogs.followLicense()
    expect(dialogs.isPersonalUse).toBe(true)

    vi.mocked(getLicenseStatus).mockResolvedValue(commercial)
    vi.mocked(getManagedLicenseState).mockResolvedValue('active')
    changed()
    await vi.waitFor(() => {
      expect(dialogs.isPersonalUse).toBe(false)
    })

    // Expired: the title says so, and the popup stays the person's own license's.
    vi.mocked(getLicenseStatus).mockResolvedValue({
      type: 'expired',
      organizationName: 'Test Corp',
      expiredAt: '2026-01-01',
      showModal: false,
    })
    vi.mocked(getManagedLicenseState).mockResolvedValue('expired')
    changed()
    await vi.waitFor(() => {
      expect(dialogs.isPersonalUse).toBe(true)
    })
    expect(dialogs.startupModalOpen).toBe(false)

    stopFollowing()
    expect(unlisten).toHaveBeenCalledOnce()
  })

  it('follows a renewal: the title drops "personal use" with nobody clicking', async () => {
    let changed = () => {}
    vi.mocked(onManagedLicenseChanged).mockResolvedValue(() => {})
    vi.mocked(onUpdateTermsChanged).mockImplementation((handler) => {
      changed = () => {
        handler({ chosen: false })
      }
      return Promise.resolve(() => {})
    })
    const ended: UpdateTerms = {
      window: { kind: 'until', lastDay: '2027-10-21' },
      managed: false,
      hasEnded: true,
      coversRunningVersion: false,
      choice: 'personalUse',
      startsNext: null,
    }
    vi.mocked(getUpdateTerms).mockResolvedValueOnce(ended)
    const dialogs = await launchedWith({ type: 'personal', showCommercialReminder: false })
    await dialogs.followLicense()
    expect(dialogs.isPersonalUse).toBe(true)
    expect(updateLicenseCommandName).toHaveBeenCalledExactlyOnceWith(true)

    vi.mocked(getLicenseStatus).mockResolvedValue(commercial)
    changed()
    await vi.waitFor(() => {
      expect(dialogs.isPersonalUse).toBe(false)
    })
  })

  it('offers details, not a key field, for an organization’s key that does not work', async () => {
    vi.mocked(getManagedLicenseState).mockResolvedValueOnce('notWorking')
    await launchedWith({ type: 'personal', showCommercialReminder: false })
    expect(updateLicenseCommandName).toHaveBeenCalledExactlyOnceWith(true)
  })

  it('swaps the key dialog for About once a key is accepted', async () => {
    const dialogs = await launchedWith({ type: 'personal', showCommercialReminder: false })
    dialogs.setLicenseKey(true)
    setCachedStatus(commercial)

    dialogs.licenseKeyAccepted()
    expect(dialogs.showLicenseKey).toBe(false)
    expect(dialogs.showAbout).toBe(true)
    expect(dialogs.isPersonalUse).toBe(false)
    expect(updateLicenseCommandName).toHaveBeenLastCalledWith(true)

    dialogs.closeAbout()
    expect(dialogs.showAbout).toBe(false)
  })

  it('re-reads the status when the key dialog closes', async () => {
    const dialogs = await launchedWith(commercial)
    dialogs.setLicenseKey(true)
    setCachedStatus({ type: 'personal', showCommercialReminder: false })

    dialogs.closeLicenseKey()
    expect(dialogs.showLicenseKey).toBe(false)
    expect(dialogs.isPersonalUse).toBe(true)
  })
})
