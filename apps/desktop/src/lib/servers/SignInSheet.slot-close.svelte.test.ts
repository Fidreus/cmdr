/**
 * Closing the sheet while its form carries a portaled `Select` (S3) or `Combobox` (NFS), wired the way
 * `routes/(main)/+layout.svelte` wires it: the sheet sits under `{#if signInRequest}{#key signInRequest}`, its
 * `request` prop reads that slot live, and `closeSignInSheet` nulls it. On svelte 5.58.1+ a portal can re-run
 * before the `{#if}` takes the sheet down. Nothing in these portals reads the request today, so the layout feeds
 * the sheet the bare slot; this fails if that changes, and the fix is `heldSlot`.
 * `lib/ui/DETAILS.md` § "A slot-fed dialog holds its last props".
 */

import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushSync, mount, unmount } from 'svelte'
import SignInSheet from './SignInSheet.svelte'
import type { SignInSheetRequest, SignInSheetResult } from './sign-in-contract'
import { buttonSaying, flush, protocolTab } from './test-helpers'
import Host from '../../../test/fixtures/nullable-slot-host-fixture.svelte'

vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  listSavedServers: vi.fn(() => Promise.resolve([])),
  hasServerSecret: vi.fn(() => Promise.resolve(false)),
  getKnownSftpServers: vi.fn(() => Promise.resolve([])),
  getKnownWebdavServers: vi.fn(() => Promise.resolve([])),
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(() => Promise.resolve(null)) }))

let mounted: ReturnType<typeof mount> | null = null

afterEach(() => {
  if (mounted) void unmount(mounted)
  mounted = null
  document.body.innerHTML = ''
})

describe('closing the sign-in sheet over a portaled field', () => {
  for (const protocol of ['S3', 'NFS']) {
    it(`takes the ${protocol} form down without reading the cleared request`, async () => {
      const results: SignInSheetResult[] = []
      const errors: unknown[] = []
      const onError = (event: ErrorEvent): void => {
        errors.push(event.error)
      }
      window.addEventListener('error', onError)

      let request = $state.raw<SignInSheetRequest | null>({
        mode: 'add',
        attempt: () => Promise.resolve({ kind: 'cancelled' }),
      } as SignInSheetRequest)
      mounted = mount(Host, {
        target: document.body.appendChild(document.createElement('div')),
        props: {
          component: SignInSheet,
          // Bare, as `+layout.svelte` reads it: nothing in these portals reads the request.
          held: false,
          slot: () => request,
          props: (current: () => SignInSheetRequest) => ({
            get request() {
              return current()
            },
            onDone: (result: SignInSheetResult) => {
              results.push(result)
              request = null
            },
          }),
        },
      })
      await flush()
      protocolTab(protocol).click()
      await flush()
      // The field's portaled list is mounted, so it's in the closing flush.
      expect(document.querySelector(protocol === 'S3' ? '.select-content' : '.combobox-content')).not.toBeNull()

      let thrown: unknown = null
      try {
        buttonSaying('Cancel').click()
        flushSync()
        await flush()
      } catch (error) {
        thrown = error
      }
      window.removeEventListener('error', onError)

      expect(thrown).toBeNull()
      expect(errors).toEqual([])
      expect(results).toHaveLength(1)
      expect(document.querySelector('#server-username')).toBeNull()
    })
  }
})
