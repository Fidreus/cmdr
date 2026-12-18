import { describe, expect, it, vi } from 'vitest'
import { loadDialogGallery } from './load-dialog-gallery'

// The real harness imports every dialog and every fixture module, which took ~4.5 s to transform
// and crossed vitest's 5 s timeout under load. This test pins the GATE, not the harness (which
// `DialogGallery.svelte.test.ts` mounts for real), so a stand-in at the same path is enough: a
// loader importing any other path would load the real file or fail, never this marker.
const harness = vi.hoisted(() => ({ default: (): void => {} }))
vi.mock('./DialogGallery.svelte', () => harness)

// Vitest runs with `import.meta.env.DEV` set, so this pins the dev side of the gate: the main
// layout gets the real harness. The release side (`null`, and no harness in the output) is a
// build-time fold, which `dialog-gallery/DETAILS.md` § "What actually reaches a production bundle"
// verifies against the built bundle.
describe('loadDialogGallery', () => {
  it('hands a dev build the harness component', async () => {
    const pending = loadDialogGallery()
    expect(pending).not.toBeNull()
    const module = await pending
    expect(module?.default).toBe(harness.default)
  })
})
