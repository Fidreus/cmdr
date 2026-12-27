/**
 * Files being edited in every state, for tests, the Debug > Components section, and the dialog
 * gallery. Dev only: nothing the app ships imports it. Copy stays raw, outside the catalog.
 */

import type { RemoteEdit, RemoteEditRefusal, RemoteEditStatus } from '#lib/ipc/bindings.js'

export function editFixture(partial: Partial<RemoteEdit> & { sessionId: string }): RemoteEdit {
  const fileName = partial.fileName ?? 'site.conf'
  return {
    volumeId: 'sftp-test',
    path: `sftp://test_user_1@testnas.local:22/srv/demo-site/${fileName}`,
    fileName,
    serverName: 'demo-server',
    place: 'server',
    listed: true,
    status: { type: 'clean' },
    autoUpload: true,
    turnedManual: false,
    hasUnsent: false,
    original: 'kept',
    canPutBack: false,
    ownerChanged: false,
    attributesUnsure: false,
    ...partial,
  }
}

const refused = (why: RemoteEditRefusal): RemoteEditStatus => ({ type: 'refused', why })

/** The states that read differently for a file inside a zip. */
function zipFixtures(nowMs: number): RemoteEdit[] {
  const inZip = (partial: Partial<RemoteEdit> & { sessionId: string }): RemoteEdit =>
    editFixture({
      volumeId: 'root',
      path: '/Users/test_user_1/Documents/demo-site.zip/www/index.html',
      fileName: 'index.html',
      serverName: 'demo-site.zip',
      place: 'zip',
      hasUnsent: true,
      ...partial,
    })
  return [
    inZip({ sessionId: 'zip-opening', status: { type: 'opening', done: 1_000, total: 4_000 }, hasUnsent: false }),
    inZip({ sessionId: 'zip-settling', status: { type: 'settling' } }),
    inZip({ sessionId: 'zip-uploading', status: { type: 'uploading', done: 96_000_000, total: 214_000_000 } }),
    inZip({
      sessionId: 'zip-saved',
      status: { type: 'saved', at: nowMs - 60_000 },
      hasUnsent: false,
      canPutBack: true,
      ownerChanged: true,
    }),
    inZip({ sessionId: 'zip-manual', status: { type: 'unsent', saves: 3, reason: 'manual' }, autoUpload: false }),
    inZip({ sessionId: 'zip-kept', status: { type: 'unsent', saves: 1, reason: 'keptFromLastRun' } }),
    inZip({ sessionId: 'zip-emptied', status: { type: 'unsent', saves: 1, reason: 'emptied' } }),
    inZip({ sessionId: 'zip-later', status: { type: 'unsent', saves: 1, reason: 'keptForLater' } }),
    inZip({ sessionId: 'zip-waiting', status: { type: 'waiting' } }),
    inZip({ sessionId: 'zip-unrecognized', status: { type: 'unrecognized', place: 1 } }),
    inZip({
      sessionId: 'zip-conflict',
      status: { type: 'conflict', conflict: 1, server: { size: 2_140, modifiedAt: 1_798_300_000 }, about: 'edit' },
    }),
    inZip({
      sessionId: 'zip-conflict-put-back',
      status: { type: 'conflict', conflict: 2, server: { size: null, modifiedAt: null }, about: 'putBack' },
    }),
    ...(
      [
        'noPermission',
        'noRoom',
        'gone',
        'accessWouldChange',
        'zipGone',
        'zipCantChange',
        'other',
        'noLocalRoom',
      ] as const
    ).map((why) => inZip({ sessionId: `zip-refused-${why}`, status: refused(why) })),
  ]
}

/** The states that read differently for a file on a phone or camera. */
function deviceFixtures(nowMs: number): RemoteEdit[] {
  const onDevice = (partial: Partial<RemoteEdit> & { sessionId: string }): RemoteEdit =>
    editFixture({
      volumeId: 'adb-test',
      path: 'adb://12345678/sdcard/Documents/notes.txt',
      fileName: 'notes.txt',
      serverName: 'Demo phone',
      place: 'device',
      hasUnsent: true,
      ...partial,
    })
  return [
    onDevice({ sessionId: 'device-opening', status: { type: 'opening', done: 1_000, total: 4_000 }, hasUnsent: false }),
    onDevice({ sessionId: 'device-settling', status: { type: 'settling' } }),
    onDevice({ sessionId: 'device-uploading', status: { type: 'uploading', done: 96_000_000, total: 214_000_000 } }),
    onDevice({
      sessionId: 'device-saved',
      status: { type: 'saved', at: nowMs - 60_000 },
      hasUnsent: false,
      canPutBack: true,
      ownerChanged: true,
    }),
    onDevice({ sessionId: 'device-manual', status: { type: 'unsent', saves: 3, reason: 'manual' }, autoUpload: false }),
    onDevice({ sessionId: 'device-kept', status: { type: 'unsent', saves: 1, reason: 'keptFromLastRun' } }),
    onDevice({ sessionId: 'device-later', status: { type: 'unsent', saves: 1, reason: 'keptForLater' } }),
    onDevice({ sessionId: 'device-waiting', status: { type: 'waiting' }, serverName: null }),
    onDevice({ sessionId: 'device-unrecognized', status: { type: 'unrecognized', place: 1 } }),
    onDevice({
      sessionId: 'device-conflict',
      status: { type: 'conflict', conflict: 1, server: { size: 2_140, modifiedAt: 1_798_300_000 }, about: 'edit' },
    }),
    onDevice({
      sessionId: 'device-conflict-put-back',
      status: { type: 'conflict', conflict: 2, server: { size: null, modifiedAt: null }, about: 'putBack' },
    }),
    ...(['noPermission', 'noRoom', 'gone', 'other', 'noLocalRoom'] as const).map((why) =>
      onDevice({ sessionId: `device-refused-${why}`, status: refused(why) }),
    ),
  ]
}

/** Every state a row can show, one file each. */
export function editFixtures(nowMs: number): RemoteEdit[] {
  const unsent = { hasUnsent: true }
  return [
    editFixture({
      sessionId: 'opening',
      fileName: 'dump.sql',
      status: { type: 'opening', done: 61_000_000, total: 214_000_000 },
      original: null,
    }),
    editFixture({
      sessionId: 'opening-unknown',
      fileName: 'app.log',
      status: { type: 'opening', done: 0, total: null },
    }),
    editFixture({ sessionId: 'clean' }),
    editFixture({ sessionId: 'settling', status: { type: 'settling' }, ...unsent }),
    editFixture({
      sessionId: 'uploading',
      fileName: 'dump-of-the-whole-demo-database-before-the-migration-to-the-new-server.sql',
      status: { type: 'uploading', done: 96_000_000, total: 214_000_000 },
      original: 'tooBig',
      ...unsent,
    }),
    editFixture({ sessionId: 'saved', fileName: 'index.html', status: { type: 'saved', at: nowMs - 60_000 } }),
    editFixture({
      sessionId: 'saved-owner',
      fileName: 'deploy.sh',
      status: { type: 'saved', at: nowMs - 3 * 86_400_000 },
      ownerChanged: true,
    }),
    editFixture({
      sessionId: 'saved-unsure',
      fileName: 'logo.svg',
      status: { type: 'saved', at: nowMs - 60_000 },
      attributesUnsure: true,
    }),
    editFixture({
      sessionId: 'manual',
      status: { type: 'unsent', saves: 3, reason: 'manual' },
      autoUpload: false,
      ...unsent,
    }),
    editFixture({
      sessionId: 'turned-manual',
      status: { type: 'unsent', saves: 3, reason: 'manual' },
      autoUpload: false,
      turnedManual: true,
      ...unsent,
    }),
    editFixture({ sessionId: 'kept', status: { type: 'unsent', saves: 1, reason: 'keptFromLastRun' }, ...unsent }),
    editFixture({ sessionId: 'emptied', status: { type: 'unsent', saves: 1, reason: 'emptied' }, ...unsent }),
    editFixture({ sessionId: 'later', status: { type: 'unsent', saves: 1, reason: 'keptForLater' }, ...unsent }),
    editFixture({ sessionId: 'waiting', status: { type: 'waiting' }, serverName: null, ...unsent }),
    editFixture({ sessionId: 'unrecognized', status: { type: 'unrecognized', place: 1 }, ...unsent }),
    editFixture({
      sessionId: 'conflict',
      status: { type: 'conflict', conflict: 1, server: { size: 2_140, modifiedAt: 1_798_300_000 }, about: 'edit' },
      ...unsent,
    }),
    editFixture({
      sessionId: 'conflict-put-back',
      status: { type: 'conflict', conflict: 2, server: { size: null, modifiedAt: null }, about: 'putBack' },
    }),
    ...(
      [
        'noPermission',
        'noRoom',
        'gone',
        'accessWouldChange',
        'other',
        'copyMissing',
        'copyUnreadable',
        'noLocalRoom',
        'trash',
      ] as const
    ).map((why) => editFixture({ sessionId: `refused-${why}`, status: refused(why), ...unsent })),
    ...deviceFixtures(nowMs),
    ...zipFixtures(nowMs),
    editFixture({ sessionId: 'reloading', status: { type: 'reloading' } }),
    editFixture({ sessionId: 'ending', status: { type: 'ending' } }),
  ]
}
