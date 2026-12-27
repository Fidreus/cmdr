/**
 * Fixtures for the three questions about files edited on servers (`#lib/remote-edit/`). Every answer
 * is a prop, so the question is the whole state: what the file is up to picks the sentences, and what
 * the look at the server found picks the button.
 */

import type { RemoteEditConflictAbout, RemoteEditPlace, RemoteEditStatus, ServerFileFacts } from '#lib/ipc/bindings.js'
import type { PutBackFlow, PutBackPhase } from '#lib/remote-edit/remote-edit-state.svelte.js'

export interface ConflictFixture {
  fileName: string
  place: RemoteEditPlace
  about: RemoteEditConflictAbout
  server: ServerFileFacts
}

export interface StopEditFixture {
  fileName: string
  place: RemoteEditPlace
  status: RemoteEditStatus['type']
}

export interface PutBackFixture {
  flow: PutBackFlow
}

const FACTS: ServerFileFacts = { size: 2_140, modifiedAt: 1_798_300_000 }
const LONG_NAME = 'nginx-reverse-proxy-configuration-for-the-demo-site-behind-the-load-balancer.production.conf'

const onServer = { fileName: 'site.conf', place: 'server' as const }
const inAZip = { fileName: 'index.html', place: 'zip' as const }

const onADevice = { fileName: 'notes.txt', place: 'device' as const }

export const conflictFixtures: Record<string, ConflictFixture | undefined> = {
  edit: { ...onServer, about: 'edit', server: FACTS },
  'put-back': { ...onServer, about: 'putBack', server: FACTS },
  'no-facts': { ...onServer, about: 'edit', server: { size: null, modifiedAt: null } },
  'long-name': { ...onServer, fileName: LONG_NAME, about: 'edit', server: FACTS },
  'in-a-zip': { ...inAZip, about: 'edit', server: FACTS },
  'in-a-zip-put-back': { ...inAZip, about: 'putBack', server: FACTS },
  'on-a-device': { ...onADevice, about: 'edit', server: FACTS },
}

export const stopEditFixtures: Record<string, StopEditFixture | undefined> = {
  unsent: { ...onServer, status: 'unsent' },
  waiting: { ...onServer, status: 'waiting' },
  unrecognized: { ...onServer, status: 'unrecognized' },
  refused: { ...onServer, status: 'refused' },
  conflict: { ...onServer, status: 'conflict' },
  'long-name': { ...onServer, fileName: LONG_NAME, status: 'unsent' },
  'in-a-zip': { ...inAZip, status: 'unsent' },
  'in-a-zip-waiting': { ...inAZip, status: 'waiting' },
  'in-a-zip-conflict': { ...inAZip, status: 'conflict' },
  'on-a-device': { ...onADevice, status: 'unsent' },
  'on-a-device-waiting': { ...onADevice, status: 'waiting' },
}

function flow(phase: PutBackPhase, from: 'list' | 'operationLog' = 'list'): PutBackFixture {
  return {
    flow: {
      target:
        from === 'list'
          ? { type: 'session', sessionId: 'gallery' }
          : { type: 'operation', operationId: 'gallery-operation' },
      fileName: 'site.conf',
      phase,
    },
  }
}

const check = {
  checkId: 'gallery-check',
  fileName: 'site.conf',
  place: 'server' as const,
  changed: null,
  hasUnsent: false,
}

export const putBackFixtures: Record<string, PutBackFixture | undefined> = {
  checking: flow({ type: 'checking' }),
  ask: flow({ type: 'asking', check }),
  changed: flow({ type: 'asking', check: { ...check, changed: FACTS } }),
  'unsent-in-list': flow({ type: 'asking', check: { ...check, hasUnsent: true } }),
  'unsent-in-log': flow({ type: 'asking', check: { ...check, hasUnsent: true } }, 'operationLog'),
  'on-a-device': flow({ type: 'asking', check: { ...check, place: 'device', changed: FACTS } }),
  'in-a-zip': flow({ type: 'asking', check: { ...check, place: 'zip', hasUnsent: true } }),
  'in-a-zip-changed': flow({ type: 'asking', check: { ...check, place: 'zip', changed: FACTS } }),
  working: flow({ type: 'working', check }, 'operationLog'),
  'server-away': flow({ type: 'refused', why: { type: 'serverAway' } }),
  'original-gone': flow({ type: 'refused', why: { type: 'originalGone' } }),
}
