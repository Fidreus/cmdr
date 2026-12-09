import { test, expect } from '@playwright/test'
import { DEMO_DESCRIPTION, DEMO_TITLE } from '../src/plugins/demo.ts'
import { collectPageErrors, skipWithoutDemo } from './demo-support.js'

// The demo smoke: only what every release's demo answers, since the website lane runs it against
// the released demo image (`demo-support.ts` says where the full suite runs). The page's `<head>` and
// the sitemap come from this site's build (`src/plugins/demo.ts`), not the image, so they're safe here.
skipWithoutDemo()

// What the hero-scroll test records in the page.
type Probe = { __scrolls: number[]; __demoFocused: boolean }

test.describe('Browser demo smoke', () => {
  test('boots the app without a page error', async ({ page }) => {
    const errors = collectPageErrors(page)
    await page.goto('/demo/')
    await expect(page).toHaveTitle(DEMO_TITLE)
    await expect(page.locator('.file-pane').first()).toBeVisible({ timeout: 30_000 })
    expect(errors.map((error) => error.message)).toEqual([])
  })

  // A real page: indexable, described, and canonical at `/demo/`, so the app's own routes (served the
  // same page by the SPA fallback, and `noindex` from nginx, which `website-docker-build` probes)
  // fold into it.
  test('is a page search engines can list', async ({ page }) => {
    await page.goto('/demo/')
    await expect(page.locator('meta[name="robots"]')).toHaveCount(0)
    await expect(page.locator('meta[name="description"]')).toHaveAttribute('content', DEMO_DESCRIPTION)
    await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', 'https://getcmdr.com/demo/')
    await expect(page.locator('meta[property="og:title"]')).toHaveAttribute('content', DEMO_TITLE)
  })

  // The app focuses its pane on boot, which scrolls its iframe into view. The hero hands the focus
  // back and undoes that scroll (`HeroLiveDemo.astro`), so a visitor already reading further down
  // stays put. It once yanked the page to the hero mid-test, so the clip E2E's drags missed.
  // Both scroll behaviors: smooth (the default) and instant (reduced motion).
  for (const reducedMotion of ['no-preference', 'reduce'] as const) {
    test(`booting in the hero never scrolls the home page (${reducedMotion} motion)`, async ({ page }) => {
      await page.emulateMedia({ reducedMotion })
      // Runs in the page and in the demo's frame: the page records every scroll position it reports,
      // so even a one-frame jump counts, and the frame flags the app's first `focus()` call.
      await page.addInitScript(() => {
        if (window === window.top) {
          const probe = window as unknown as Probe
          probe.__scrolls = []
          probe.__demoFocused = false
          window.addEventListener('scroll', () => probe.__scrolls.push(window.scrollY))
          return
        }
        const focus = HTMLElement.prototype.focus
        HTMLElement.prototype.focus = function (this: HTMLElement, options?: FocusOptions) {
          focus.call(this, options)
          ;(window.top as unknown as Probe).__demoFocused = true
        }
      })
      await page.goto('/')
      await page.locator('[data-product-clip]').first().scrollIntoViewIfNeeded()
      const readingAt = await page.evaluate(() => window.scrollY)
      expect(readingAt).toBeGreaterThan(0)
      await page.evaluate(() => (window as unknown as Probe).__scrolls.splice(0))

      await expect
        .poll(() => page.evaluate(() => (window as unknown as Probe).__demoFocused), { timeout: 30_000 })
        .toBe(true)
      await expect.poll(() => page.evaluate(() => document.activeElement?.tagName)).not.toBe('IFRAME')
      // Two frames, so a scroll the focus caused has rendered and reported itself.
      await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))))

      const scrolls = await page.evaluate(() => (window as unknown as Probe).__scrolls)
      expect(scrolls.filter((y) => y !== readingAt)).toEqual([])
      expect(await page.evaluate(() => window.scrollY)).toBe(readingAt)
    })
  }

  test('is in the sitemap, alone of everything under /demo/', async ({ request }) => {
    const sitemap = await (await request.get('/sitemap-0.xml')).text()
    const demoUrls = [...sitemap.matchAll(/<loc>([^<]*\/demo\/[^<]*)<\/loc>/g)].map((match) => match[1])
    expect(demoUrls).toEqual(['https://getcmdr.com/demo/'])
  })

  // The real listing engine (crates/cmdr-demo, loaded by apps/desktop/src/lib/demo/listing.ts)
  // answers the pane: a missing `.wasm`, a CSP block, or a wire mismatch leaves it on `..` alone.
  test('lists the home folder in a pane', async ({ page }) => {
    const errors = collectPageErrors(page)
    await page.goto('/demo/')
    // More than one row, so the `..` row alone doesn't count as a listing.
    await expect(page.locator('.file-pane').first().locator('.file-entry').nth(1)).toBeVisible({ timeout: 30_000 })
    expect(errors.map((error) => error.message)).toEqual([])
  })
})
