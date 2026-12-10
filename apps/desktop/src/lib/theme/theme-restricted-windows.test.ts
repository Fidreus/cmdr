/**
 * The restricted windows (viewer, queue) get the theme over IPC only, with the grants they
 * already had: the module reads `get_active_theme` (an app command, which the tauri-specta
 * handler serves outside the capability ACL) and listens for `cmdr-theme-changed`. So their
 * capability files stay exactly as they were, with no store grant: never read the setting there.
 */
import { describe, expect, it } from 'vitest'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { windowSettingsAccess } from '#lib/settings/window-settings.js'

const capabilities = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../src-tauri/capabilities')

function permissions(file: string): string[] {
  const capability = JSON.parse(readFileSync(path.join(capabilities, file), 'utf8')) as { permissions: string[] }
  return capability.permissions
}

/** The grants these windows had before themes. A theme needs none beyond them. */
const PINNED: Record<string, string[]> = {
  'viewer.json': [
    'core:window:allow-close',
    'core:window:allow-set-title',
    'core:window:allow-set-focus',
    'core:window:allow-start-dragging',
    'core:window:allow-internal-toggle-maximize',
    'core:event:allow-listen',
    'core:event:allow-unlisten',
    'clipboard-manager:allow-write-text',
    'dialog:allow-save',
  ],
  'queue.json': [
    'core:window:allow-close',
    'core:window:allow-set-focus',
    'core:window:allow-set-title',
    'core:window:allow-set-min-size',
    'core:window:allow-set-max-size',
    'core:window:allow-set-effects',
    'core:window:allow-start-dragging',
    'core:window:allow-internal-toggle-maximize',
    'core:window:allow-outer-position',
    'core:window:allow-outer-size',
    'core:window:allow-scale-factor',
    'core:event:default',
    'core:app:allow-set-app-theme',
    'core:webview:allow-internal-toggle-devtools',
  ],
}

describe('the restricted windows get the theme with the grants they had', () => {
  it('are the viewer and the queue', () => {
    expect(windowSettingsAccess('/viewer')).toBe('restricted')
    expect(windowSettingsAccess('/queue')).toBe('restricted')
  })

  for (const [file, pinned] of Object.entries(PINNED)) {
    it(`${file} is unchanged, can listen for the theme event, and has no store`, () => {
      const granted = permissions(file)
      expect(granted).toEqual(pinned)
      expect(granted.some((p) => p === 'core:event:allow-listen' || p === 'core:event:default')).toBe(true)
      expect(granted.some((p) => p.startsWith('store:'))).toBe(false)
    })
  }
})
