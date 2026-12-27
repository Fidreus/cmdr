/**
 * Whether a pane is in the trash: asked once per folder, `false` until the backend answers, and never
 * asked for a folder whose path names no trash.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushSync } from 'svelte'

const isInTrashFolder = vi.hoisted(() => vi.fn<(path: string) => Promise<boolean>>())
vi.mock('#lib/tauri-commands/index.js', () => ({ isInTrashFolder }))

import { isTrashFolder } from './trash-place.svelte'

beforeEach(() => {
  isInTrashFolder.mockReset()
})

describe('isTrashFolder', () => {
  it('tells its readers once the backend answers, and asks once', async () => {
    isInTrashFolder.mockResolvedValue(true)
    const seen: boolean[] = []
    const stop = $effect.root(() => {
      $effect(() => {
        seen.push(isTrashFolder('/Users/test_user_1/.Trash'))
      })
    })
    flushSync()
    await vi.waitFor(() => {
      flushSync()
      expect(seen).toEqual([false, true])
    })
    expect(isTrashFolder('/Users/test_user_1/.Trash')).toBe(true)
    expect(isInTrashFolder).toHaveBeenCalledOnce()
    stop()
  })

  it('takes the backend’s no for a namesake', async () => {
    isInTrashFolder.mockResolvedValue(false)
    expect(isTrashFolder('/work/.Trash/old')).toBe(false)
    await vi.waitFor(() => {
      expect(isInTrashFolder).toHaveBeenCalledOnce()
    })
    expect(isTrashFolder('/work/.Trash/old')).toBe(false)
  })

  it('never asks about a folder whose path names no trash', () => {
    for (const path of [
      '/',
      '/Users/test_user_1/Trash',
      '/work/my.Trash',
      '/work/.Trashy',
      'sftp://testnas.local/srv',
    ]) {
      expect(isTrashFolder(path), path).toBe(false)
    }
    expect(isInTrashFolder).not.toHaveBeenCalled()
  })

  it('asks again after an answer that never came', async () => {
    isInTrashFolder.mockRejectedValueOnce(new Error('timed out')).mockResolvedValueOnce(true)
    expect(isTrashFolder('/Volumes/Stick/.Trashes/501')).toBe(false)
    await vi.waitFor(() => {
      isTrashFolder('/Volumes/Stick/.Trashes/501')
      expect(isInTrashFolder).toHaveBeenCalledTimes(2)
    })
    await vi.waitFor(() => {
      expect(isTrashFolder('/Volumes/Stick/.Trashes/501')).toBe(true)
    })
  })
})
