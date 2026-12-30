import { expect, it, vi } from 'vitest'

vi.mock('#lib/stores/volume-store.svelte.js', () => ({
  getVolumes: () => [{ id: 'root', name: 'Disk', path: '/', fsType: 'apfs', category: 'main_volume' }],
}))
vi.mock('#lib/settings/reactive-settings.svelte.js', () => ({ getShowVirtualGitPortal: () => true }))

import { rememberPlainFolder, resetPlainFoldersForTests } from './plain-folders.svelte'
import { capabilitiesForPane } from './volume-capabilities'

it("gives a real folder named like an archive or a snapshot view its drive's row once the backend said so", () => {
  try {
    for (const folder of ['/x/old.tar', '/x/Browse snapshots']) {
      expect(capabilitiesForPane('root', folder).canWrite, 'by its name alone').toBe(false)
      rememberPlainFolder(folder, true)
      for (const path of [folder, `${folder}/sub`]) {
        expect(capabilitiesForPane('root', path).kind, path).toBe('local')
        expect(capabilitiesForPane('root', path).canWrite, path).toBe(true)
      }
      // An archive in it is one, and so is one that took the folder's place.
      expect(capabilitiesForPane('root', `${folder}/in.7z`).canWrite).toBe(false)
      rememberPlainFolder(folder, false)
      expect(capabilitiesForPane('root', folder).canWrite).toBe(false)
    }
  } finally {
    resetPlainFoldersForTests()
  }
})
