/** The names of what a move takes, when nobody picked it in a pane just now (a clipboard entry another run or app wrote). */
import { describe, expect, it } from 'vitest'
import { flushMicrotasks, mountDialog } from './test-transfer-dialog-harness'

const FOLDER = 'sftp://test_user_1@testnas.local:22/clip'

async function namesOf(sourcePaths: string[], namesItems?: boolean): Promise<(string | null)[]> {
  const target = mountDialog({ operationType: 'move', sourcePaths, sourceFolderPath: FOLDER, namesItems })
  await flushMicrotasks()
  return [...target.querySelectorAll('.source-names li')].map((item) => item.textContent)
}

describe('the names in the transfer dialog', () => {
  it('says each item, and where a deeper one is', async () => {
    expect(await namesOf([`${FOLDER}/a.jpg`, `${FOLDER}/old/b.jpg`], true)).toEqual(['a.jpg', 'old/b.jpg'])
  })

  it('says how many more there are past the first five', async () => {
    const paths = Array.from({ length: 8 }, (_, i) => `${FOLDER}/${String(i)}.jpg`)
    expect(await namesOf(paths, true)).toEqual(['0.jpg', '1.jpg', '2.jpg', '3.jpg', '4.jpg', 'and 3 more'])
  })

  it('stays out of a transfer picked in a pane', async () => {
    expect(await namesOf([`${FOLDER}/a.jpg`])).toEqual([])
  })
})
