import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const isPlainFolder = vi.fn<(asked: { volumeId: string; path: string }) => Promise<boolean>>()
vi.mock('#lib/tauri-commands/index.js', () => ({
  isPlainFolder: (volumeId: string, path: string) => isPlainFolder({ volumeId, path }),
}))

import { ANSWER_PATIENCE_MS, askAboutPlainFolders } from './ask-plain-folders'
import { isKnownPlainFolder, rememberPlainFolder, resetPlainFoldersForTests } from './plain-folders.svelte'

const FOLDER = '/Volumes/test/old.tar'

function takesWrites(path: string): boolean {
  const segments = path.split('/')
  return isKnownPlainFolder(segments, segments.length)
}

/** The next ask waits for the returned function to answer it. */
function nextAskWaits(): (isPlain: boolean) => void {
  let answer: (isPlain: boolean) => void = () => {}
  isPlainFolder.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        answer = resolve
      }),
  )
  return (isPlain) => {
    answer(isPlain)
  }
}

describe('askAboutPlainFolders', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    isPlainFolder.mockReset()
    resetPlainFoldersForTests()
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('remembers a real folder, and stops at the first that is not one', async () => {
    isPlainFolder.mockResolvedValueOnce(true).mockResolvedValueOnce(false)
    await askAboutPlainFolders('v', `${FOLDER}/a.zip/b.zip`)
    expect(takesWrites(FOLDER)).toBe(true)
    expect(takesWrites(`${FOLDER}/a.zip`)).toBe(false)
    expect(isPlainFolder).toHaveBeenCalledTimes(2)
  })

  it('a late yes from before an archive took the place loses to the newer no', async () => {
    const answerOld = nextAskWaits()
    const old = askAboutPlainFolders('v', FOLDER)
    isPlainFolder.mockResolvedValueOnce(false)
    await askAboutPlainFolders('v', FOLDER)

    answerOld(true)
    await old
    expect(takesWrites(FOLDER)).toBe(false)
  })

  it('an outrun ask still asks about the folders further down its own path', async () => {
    const answerOld = nextAskWaits()
    const old = askAboutPlainFolders('v', `${FOLDER}/a.zip`)
    isPlainFolder.mockResolvedValue(true)
    await askAboutPlainFolders('v', FOLDER)

    answerOld(true)
    await old
    expect(takesWrites(`${FOLDER}/a.zip`)).toBe(true)
  })

  it('a lost answer takes back an earlier yes', async () => {
    rememberPlainFolder(FOLDER, true)
    isPlainFolder.mockRejectedValueOnce(new Error('gone'))
    await askAboutPlainFolders('v', FOLDER)
    expect(takesWrites(FOLDER)).toBe(false)
  })

  it('a slow answer takes back an earlier yes until it lands', async () => {
    rememberPlainFolder(FOLDER, true)
    const answer = nextAskWaits()
    const asked = askAboutPlainFolders('v', FOLDER)
    await vi.advanceTimersByTimeAsync(ANSWER_PATIENCE_MS - 1)
    expect(takesWrites(FOLDER)).toBe(true)
    await vi.advanceTimersByTimeAsync(1)
    expect(takesWrites(FOLDER)).toBe(false)

    answer(true)
    await asked
    expect(takesWrites(FOLDER)).toBe(true)
  })
})
