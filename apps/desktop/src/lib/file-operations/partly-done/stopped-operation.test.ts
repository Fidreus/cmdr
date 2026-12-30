import { expect, it, vi } from 'vitest'
import type { OperationSnapshot } from '#lib/ipc/bindings.js'
import { stoppedOperation } from './stopped-operation'
import { keptRow } from './test-left-behind'

const hooks = vi.hoisted(() => ({ rows: [] as { snapshot: OperationSnapshot; progress: null }[] }))
vi.mock('../queue/main-window-operations.svelte', () => ({ getMainWindowOperationRows: () => hooks.rows }))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))

it('names the server of a job this window only watched, whose path is “/”', () => {
  const items = { count: 1, kinds: null, names: ['a'], from: '~/photos', to: 'testnas', zipEdit: null }
  hooks.rows = [{ snapshot: keptRow({ status: 'failed', destination: '/', items }), progress: null }]
  expect(stoppedOperation('op-1', null)).toMatchObject({ sourceName: 'photos', destinationName: 'testnas' })
  hooks.rows = []
  expect(stoppedOperation('op-1', null)).toMatchObject({ sourcePath: null, sourceName: '' })
})

it('names the folders the dialog showed, over the one the first file of a Retry is in', () => {
  const items = { count: 2, kinds: null, names: ['a'], from: '~/photos/february', to: 'testnas', zipEdit: null }
  hooks.rows = [{ snapshot: keptRow({ status: 'failed', items }), progress: null }]
  const names = { source: 'photos', destination: 'testnas' }
  const shown = { sourcePath: '/card/photos', destinationPath: '/', names }
  expect(stoppedOperation('op-1', null, shown)).toMatchObject({ sourceName: 'photos', destinationName: 'testnas' })
})

it('knows an extract, which is a copy by its type', () => {
  const items = { count: 1, kinds: null, names: ['a.zip'], from: '~', to: '~/a', zipEdit: null, extracts: true }
  hooks.rows = [{ snapshot: keptRow({ status: 'failed', items }), progress: null }]
  expect(stoppedOperation('op-1', null)?.extracts).toBe(true)
  hooks.rows = [{ snapshot: keptRow({ status: 'failed' }), progress: null }]
  expect(stoppedOperation('op-1', null)?.extracts).toBe(false)
})
