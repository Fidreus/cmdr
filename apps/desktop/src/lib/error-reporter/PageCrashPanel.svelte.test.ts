/**
 * Behavior tests for the window crash panel's Reload button.
 */

import { afterEach, describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import PageCrashPanel from './PageCrashPanel.svelte'

vi.mock('#lib/logging/logger.js', () => ({
  getAppLogger: () => ({ debug: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn() }),
}))
// A window other than main, so the panel doesn't host the report dialog.
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'viewer' }) }))
vi.mock('./error-report-flow.svelte', () => ({
  openErrorReportFor: vi.fn(),
  errorReportFlow: { open: false },
  hostErrorReportDialog: () => () => {},
}))
vi.mock('./breadcrumbs', () => ({ recordBreadcrumb: vi.fn() }))

let mounted: ReturnType<typeof mount> | null = null

afterEach(() => {
  if (mounted) void unmount(mounted)
  mounted = null
  document.body.innerHTML = ''
})

describe('PageCrashPanel', () => {
  // Regression: `+error.svelte` passes `reloadWindow`, whose optional parameter is the location
  // to reload. Handing it the click event made Reload throw `target.reload is not a function`.
  it('Reload calls onReload with no arguments, never the click event', async () => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    const onReload = vi.fn()
    mounted = mount(PageCrashPanel, { target, props: { detail: null, onReload } })
    await tick()

    const reload = Array.from(target.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Reload')
    expect(reload).toBeDefined()
    reload?.click()

    expect(onReload).toHaveBeenCalledOnce()
    expect(onReload).toHaveBeenCalledWith()
  })
})
