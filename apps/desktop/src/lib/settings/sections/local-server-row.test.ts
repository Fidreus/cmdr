import { describe, it, expect } from 'vitest'
import type { LocalServerState } from '#lib/ipc/bindings.js'
import { serverRowView, type ServerRowInput } from './local-server-row'

function view(state: LocalServerState, extra: Partial<ServerRowInput> = {}) {
  return serverRowView({ state, unloadsInSecs: null, pid: null, port: null, isRestarting: false, ...extra })
}

describe('serverRowView', () => {
  it('reads an idle unload as healthy, with Load now and no Stop', () => {
    const row = view('unloaded')
    expect(row.text).toBe('Unloaded to save memory')
    expect(row.detail).toBe('loads on next use')
    expect(row.action).toBe('load')
  })

  it('shows the load in progress, still stoppable', () => {
    const row = view('loading')
    expect(row.text).toBe('Loading the model…')
    expect(row.action).toBe('stop')
  })

  it('counts down to the unload in whole minutes, rounded up', () => {
    expect(view('running', { unloadsInSecs: 241, pid: 42, port: 4242 }).detail).toBe(
      'unloads in 5m · PID 42 · port 4242',
    )
    expect(view('running', { unloadsInSecs: 5 }).detail).toBe('unloads in 1m')
  })

  it('names no unload while the setting is off or a request runs', () => {
    const row = view('running', { pid: 42, port: 4242 })
    expect(row.text).toBe('Running')
    expect(row.detail).toBe('PID 42 · port 4242')
    expect(row.action).toBe('stop')
  })

  it('says a Stop stays off until Start', () => {
    const row = view('stopped')
    expect(row.text).toBe('Stopped')
    expect(row.detail).toBe('stays off until you start it')
    expect(row.action).toBe('start')
  })

  it('offers Try again after a start that didn’t work', () => {
    const row = view('failed')
    expect(row.text).toBe('Couldn’t start')
    expect(row.action).toBe('retry')
  })

  it('has no button without a model', () => {
    expect(view('notInstalled').action).toBeNull()
  })

  it('keeps Restarting… through the Apply restart’s own stop', () => {
    const row = view('stopped', { isRestarting: true })
    expect(row.text).toBe('Restarting…')
  })
})
