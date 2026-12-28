/**
 * The hosts the backend reports after launch: each shows up once, takes its resolved address,
 * and goes with everything noted about it. Plus what forgetting a password leaves behind.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import type { NetworkHost } from '../types'

const { ipc, heard } = vi.hoisted(() => {
  const heard: {
    found?: (host: NetworkHost) => void
    lost?: (id: string) => void
    resolved?: (host: NetworkHost) => void
  } = {}
  const on = (name: keyof typeof heard) =>
    vi.fn((listener: never) => {
      heard[name] = listener
      return Promise.resolve(() => {})
    })
  return {
    heard,
    ipc: {
      setServersViewShown: vi.fn(() => Promise.resolve()),
      listNetworkHosts: vi.fn(() => Promise.resolve([])),
      getNetworkDiscoveryState: vi.fn(() => Promise.resolve('idle')),
      onNetworkHostFound: on('found'),
      onNetworkHostLost: on('lost'),
      onNetworkHostResolved: on('resolved'),
      onNetworkDiscoveryStateChanged: vi.fn(() => Promise.resolve(() => {})),
      resolveNetworkHost: vi.fn((): Promise<NetworkHost | null> => Promise.resolve(null)),
      deleteSmbCredentials: vi.fn(() => Promise.resolve()),
    },
  }
})
vi.mock('#lib/tauri-commands/index.js', () => ipc)

import {
  cleanupNetworkDiscovery,
  forgetCredentials,
  getCredentialStatus,
  getListedAccount,
  getNetworkHosts,
  initNetworkDiscovery,
  setCredentialStatus,
  setListedAccount,
} from './network-store.svelte'

const unresolved: NetworkHost = { id: 'testnas', name: 'Testnas', port: 445, source: 'discovered' }
const resolved: NetworkHost = { ...unresolved, hostname: 'testnas.local', ipAddress: '192.0.2.10' }

describe('the hosts the backend reports', () => {
  beforeEach(async () => {
    vi.clearAllMocks()
    await initNetworkDiscovery()
  })
  afterEach(() => {
    heard.lost?.('testnas')
    cleanupNetworkDiscovery()
  })

  it('lists a host found twice once, with the address its own lookup brings', async () => {
    ipc.resolveNetworkHost.mockResolvedValue(resolved)
    heard.found?.(unresolved)
    heard.found?.(unresolved)
    await vi.waitFor(() => {
      expect(getNetworkHosts()).toEqual([resolved])
    })
    expect(ipc.resolveNetworkHost, 'one lookup at a time').toHaveBeenCalledTimes(1)
  })

  it('takes an address the browse announces, and keeps a host whose lookup breaks down', async () => {
    ipc.resolveNetworkHost.mockRejectedValue(new Error('no answer'))
    heard.found?.(unresolved)
    await Promise.resolve()
    expect(getNetworkHosts()).toEqual([unresolved])
    heard.resolved?.(resolved)
    expect(getNetworkHosts()).toEqual([resolved])
  })

  it('drops a lost host with the account it was listed as', () => {
    heard.found?.(resolved)
    setListedAccount('testnas', { kind: 'guest' })
    heard.lost?.('testnas')
    expect(getNetworkHosts()).toEqual([])
    expect(getListedAccount('testnas')).toBeUndefined()
  })
})

describe('forgetting a server’s password', () => {
  it('deletes it, and the server then has none under any spelling of its name', async () => {
    setCredentialStatus('Testnas', 'has_creds')
    await forgetCredentials('Testnas')
    expect(ipc.deleteSmbCredentials).toHaveBeenCalledWith('Testnas', null)
    expect(getCredentialStatus('TESTNAS')).toBe('no_creds')
  })
})
