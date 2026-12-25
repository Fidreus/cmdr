import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { VolumeInfo } from '../types'

const { placeLanding } = vi.hoisted(() => ({ placeLanding: vi.fn() }))
vi.mock('#lib/tauri-commands/index.js', () => ({ placeLanding }))

import { landingOfVolume } from './volume-landing'

const row = (id: string, landingPath: string | null): VolumeInfo => ({
  id,
  name: 'Testnas',
  path: '/',
  category: 'network',
  isEjectable: false,
  landingPath,
})

const SFTP = 'sftp-testnas-local-22-test_user_1'
const HOME = 'sftp://test_user_1@testnas.local:22/home/test_user_1'

describe('landingOfVolume', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('asks the backend for an SFTP server, whose row can still lack the home folder', async () => {
    placeLanding.mockResolvedValue(HOME)
    expect(await landingOfVolume(SFTP, [row(SFTP, null)])).toBe(HOME)
    expect(await landingOfVolume(SFTP, []), 'nor need it be listed yet').toBe(HOME)
  })

  it('takes the row at its word when the backend can’t be asked', async () => {
    placeLanding.mockRejectedValue(new Error('no bridge'))
    expect(await landingOfVolume(SFTP, [row(SFTP, HOME)])).toBe(HOME)
  })

  it('reads every other volume off its row, asking nothing', async () => {
    const webdav = 'webdav-testnas-local-443-test_user_1'
    expect(await landingOfVolume(webdav, [row(webdav, 'webdav://test_user_1@testnas.local:443/dav')])).toBe(
      'webdav://test_user_1@testnas.local:443/dav',
    )
    expect(await landingOfVolume('external', [])).toBeNull()
    expect(placeLanding).not.toHaveBeenCalled()
  })
})
