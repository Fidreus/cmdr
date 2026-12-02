import { describe, it, expect, vi, beforeEach } from 'vitest'
import { fetchSettingsAdoptionData } from './settings-adoption.js'
import { clearMemoryCache } from '../cache.js'

const env = { LICENSE_SERVER_ADMIN_TOKEN: 'test-admin-token' }
const selection = { range: '30d', end: null } as const

function respond(body: unknown) {
  return { ok: true, status: 200, json: () => Promise.resolve(body), text: () => Promise.resolve('') }
}

describe('fetchSettingsAdoptionData fullDiskAccess', () => {
  beforeEach(() => {
    vi.restoreAllMocks()
    clearMemoryCache()
  })

  it('counts the raw Full Disk Access rows from the builds that report the real grant', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        respond({
          installs: [],
          values: [],
          fullDiskAccess: [
            { appVersion: '0.62.0', granted: true, installs: 9 },
            { appVersion: '0.63.0', granted: true, installs: 3 },
            { appVersion: '0.63.0', granted: false, installs: 1 },
          ],
        }),
      ),
    )
    const result = await fetchSettingsAdoptionData(env, selection)
    if (!result.ok) throw new Error(result.error)
    expect(result.data.fullDiskAccess).toEqual({ eligible: 4, granted: 3 })
  })

  it('is null against a Worker that predates the read, never a zero', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(respond({ installs: [], values: [] })))
    const result = await fetchSettingsAdoptionData(env, selection)
    if (!result.ok) throw new Error(result.error)
    expect(result.data.fullDiskAccess).toBeNull()
  })
})
