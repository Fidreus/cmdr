/** Which changes between two lists are worth saying, and which must stay quiet. */
import { describe, expect, it } from 'vitest'
import type { RemoteEdit, RemoteEditStatus } from '#lib/ipc/bindings.js'
import { editFixture } from './edit-fixtures'
import { editNews, type EditNews, type EditWish, type PendingWish } from './edit-news'

const file = (status: RemoteEditStatus, more: Partial<RemoteEdit> = {}): RemoteEdit =>
  editFixture({ sessionId: 's1', status, ...more })
const CLEAN = file({ type: 'clean' })
const SETTLING = file({ type: 'settling' }, { hasUnsent: true })
const UPLOADING = file({ type: 'uploading', done: 1, total: 2 }, { hasUnsent: true })
const SAVED = file({ type: 'saved', at: 1_000 })
const SAVED_AGAIN = file({ type: 'saved', at: 2_000 })
const CONFLICT = file(
  { type: 'conflict', conflict: 1, server: { size: null, modifiedAt: null }, about: 'edit' },
  { hasUnsent: true },
)

/** Plays lists one after another and returns everything said. `wish` is made after the first. */
function play(lists: RemoteEdit[][], wish?: EditWish): { said: EditNews['type'][]; wishes: Map<string, PendingWish> } {
  let wishes = new Map<string, PendingWish>()
  const said: EditNews['type'][] = []
  lists.forEach((after, i) => {
    const result = editNews({ before: i === 0 ? null : lists[i - 1], after, wishes })
    said.push(...result.news.map((item) => item.type))
    wishes = result.wishes
    if (i === 0 && wish !== undefined) {
      const status = after.at(0)?.status
      wishes.set('s1', { wish, moved: false, savedAt: status?.type === 'saved' ? status.at : null })
    }
  })
  return { said, wishes }
}

const STOP: EditWish = { type: 'stop', trashed: false, offersPutBack: true }

describe('a first save', () => {
  it('is news for a file opened just to look at it', () => {
    expect(play([[], [SETTLING]]).said).toEqual(['firstSave'])
  })

  it('isn’t for one F4 listed from the start', () => {
    const opening = file({ type: 'opening', done: 0, total: null })
    expect(play([[], [opening], [CLEAN], [SETTLING], [SAVED]]).said).toEqual([])
    expect(play([[], [CLEAN], [SETTLING]]).said).toEqual([])
  })

  it('is once per file, and never for the list a window starts with', () => {
    expect(play([[], [SETTLING], [UPLOADING], [SAVED], [SETTLING]]).said).toEqual(['firstSave'])
    expect(play([[SETTLING]]).said).toEqual([])
  })
})

describe('stopping', () => {
  it('is said once the file leaves the list, however long the upload before it takes', () => {
    expect(play([[SAVED], [SAVED]], STOP).said).toEqual([])
    expect(play([[SETTLING], [UPLOADING], [SAVED], []], STOP).said).toEqual(['stopped'])
  })

  it('isn’t said when a conflict kept the file, even if it goes later', () => {
    expect(play([[SETTLING], [UPLOADING], [CONFLICT], []], STOP).said).toEqual(['problem'])
  })

  it('isn’t said of a file Cmdr let go of by itself', () => {
    expect(play([[SAVED], []]).said).toEqual([])
  })
})

describe('an answer', () => {
  it('says the original is back only once the server took it', () => {
    const putBack: EditWish = { type: 'putBack' }
    expect(play([[SAVED], [SAVED]], putBack).said).toEqual([])
    expect(play([[SAVED], [UPLOADING], [SAVED_AGAIN]], putBack).said).toEqual(['putBackDone'])
    // A small file: the upload fell between two lists.
    expect(play([[SAVED], [SAVED_AGAIN]], putBack).said).toEqual(['putBackDone'])
    expect(play([[SAVED], [UPLOADING], [CONFLICT], [SAVED_AGAIN]], putBack).said).toEqual(['problem'])
  })

  it('names the new file once the copy is up', () => {
    const copy = file({ type: 'saved', at: 3_000 }, { fileName: 'site (my edit).conf' })
    const { news } = editNews({
      before: [UPLOADING],
      after: [copy],
      wishes: new Map([['s1', { wish: { type: 'saveCopy', fileName: 'site.conf' }, moved: true, savedAt: null }]]),
    })
    expect(news).toEqual([{ type: 'savedAsNew', edit: copy, wish: { type: 'saveCopy', fileName: 'site.conf' } }])
  })

  it('says the server’s version is here once the copy was replaced', () => {
    expect(play([[CONFLICT], [file({ type: 'reloading' })], [CLEAN]], { type: 'useServers' }).said).toEqual([
      'usingServers',
    ])
  })
})

describe('what an earlier run left', () => {
  const kept = file({ type: 'unsent', saves: 1, reason: 'keptFromLastRun' }, { hasUnsent: true })

  it('is said at launch, with every one of them', () => {
    const other = { ...kept, sessionId: 's2' }
    const { news } = editNews({ before: null, after: [kept, other], wishes: new Map() })
    expect(news).toEqual([{ type: 'kept', edits: [kept, other] }])
  })

  it('is said when the launch finds it after the window asked, and once', () => {
    expect(play([[], [kept], [kept]]).said).toEqual(['kept'])
  })
})

describe('a problem', () => {
  it('is announced as it starts, never an upload that goes well', () => {
    const waiting = file({ type: 'waiting' }, { hasUnsent: true })
    expect(play([[SAVED], [SETTLING], [UPLOADING], [SAVED_AGAIN]]).said).toEqual([])
    expect(play([[SAVED], [waiting], [waiting], [UPLOADING], [SAVED_AGAIN]]).said).toEqual(['problem'])
  })
})
