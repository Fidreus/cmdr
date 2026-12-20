import { describe, expect, it } from 'vitest'
import { followServerForget, type ServerForgetFollowDeps } from './server-forget-follow'

/** Remembered paths in memory, the way `lastUsedPaths` holds them. */
function remembered(initial: Record<string, string>): {
  paths: Record<string, string>
  deps: ServerForgetFollowDeps
} {
  const paths = { ...initial }
  return {
    paths,
    deps: {
      getLastUsedPath: (volumeId) => Promise.resolve(paths[volumeId]),
      forgetLastUsedPath: (volumeId) => {
        // eslint-disable-next-line @typescript-eslint/no-dynamic-delete -- a test double of a keyed store
        delete paths[volumeId]
        return Promise.resolve()
      },
    },
  }
}

describe('followServerForget', () => {
  // Found by the Linux SMB E2E (2026-12-20): a server forgotten and added again opened its share
  // inside the folder a pane last used there, and Servers reopened its share list.
  it('forgets the folders remembered on the server’s places and its share list', async () => {
    const { paths, deps } = remembered({
      'smb-10-0-0-4-445-public-1': '/Volumes/public/e2e-playwright',
      network: 'smb://10.0.0.4',
      root: '/Users/test_user_1',
    })

    await followServerForget(
      { volumeIds: ['manual-10-0-0-4-445', 'smb-10-0-0-4-445-public-1'], shareListPaths: ['smb://10.0.0.4'] },
      deps,
    )

    expect(paths).toEqual({ root: '/Users/test_user_1' })
  })

  it('keeps Servers’ remembered path when it’s on another server', async () => {
    const { paths, deps } = remembered({ network: 'smb://testnas' })

    await followServerForget({ volumeIds: ['manual-10-0-0-4-445'], shareListPaths: ['smb://10.0.0.4'] }, deps)

    expect(paths).toEqual({ network: 'smb://testnas' })
  })

  it('matches a share list by whole components, with or without the trailing slash', async () => {
    const one = remembered({ network: 'smb://10.0.0.4/' })
    await followServerForget({ volumeIds: [], shareListPaths: ['smb://10.0.0.4'] }, one.deps)
    expect(one.paths).toEqual({})

    const other = remembered({ network: 'smb://10.0.0.40' })
    await followServerForget({ volumeIds: [], shareListPaths: ['smb://10.0.0.4'] }, other.deps)
    expect(other.paths).toEqual({ network: 'smb://10.0.0.40' })
  })
})
