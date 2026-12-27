/**
 * The `transfer-error` states beyond one per variant, and the shape every state has. `transfer-error.ts`
 * holds the variants and the rules for a fixture.
 */

import type { TransferOperationType, WriteOperationError } from '#lib/file-explorer/types.js'
import type { ProgressAtStop } from '#lib/tauri-commands/index.js'

/** Props of `TransferErrorDialog.svelte`, minus its callbacks. */
export interface TransferErrorFixture {
  operationType: TransferOperationType
  error: WriteOperationError
  /** How far the operation got, for the variants whose copy says so. */
  progressAtStop?: ProgressAtStop
}

/**
 * States where one variant renders a meaningfully different layout. Only
 * `files_too_large_for_filesystem` does: its message factory has a distinct
 * single-file branch that names the file inline instead of counting.
 */
export const extraStates: Record<string, TransferErrorFixture> = {
  'server_connection_lost-delete': {
    operationType: 'delete',
    error: {
      type: 'server_connection_lost',
      path: '/Volumes/archive/photos/2019/DSC01142.arw',
      volumeName: 'Testnas',
      gaveUpAfterSecs: 900,
    },
  },
  // A copy whose answered Overwrite would replace a folder holding a mounted share.
  'mounted_volume_inside-copy': {
    operationType: 'copy',
    error: { type: 'mounted_volume_inside', mountPoint: '/Users/test_user_11/projects/backup/nas', action: 'replace' },
  },
  // A move onto a share whose files carry no id, meeting a file of the same name.
  'cant_tell_if_same_file-move': {
    operationType: 'move',
    error: { type: 'cant_tell_if_same_file', path: '//testnas.local/public/reports/notes.txt' },
  },
  // A compress on such a share whose archive name is already taken.
  'cant_tell_if_same_file-compress': {
    operationType: 'compress',
    error: { type: 'cant_tell_if_same_file', path: '//testnas.local/public/reports/reports.zip' },
  },
  // A compress of a folder with a log an app is still writing to.
  'source_changed-compress': {
    operationType: 'compress',
    error: { type: 'source_changed', path: '/Users/test_user_11/projects/webshop/logs/server.log' },
  },
  // A move onto an external drive of a project folder holding a mounted share.
  'mounted_volume_inside-move': {
    operationType: 'move',
    error: { type: 'mounted_volume_inside', mountPoint: '/Users/test_user_11/projects/backup/nas', action: 'move' },
  },
  // A delete on a share while every direct connection is off.
  'folders_may_be_links-all-off': {
    operationType: 'delete',
    error: {
      type: 'folders_may_be_links',
      path: '/Volumes/Photos/album',
      volumeId: 'smb://testnas.local/photos',
      share: 'Photos',
      why: 'switchedOffForAll',
    },
  },
  // A move off a share whose server is too old to name its links.
  'folders_may_be_links-old-server': {
    operationType: 'move',
    error: {
      type: 'folders_may_be_links',
      path: '/Volumes/Photos/album',
      volumeId: 'smb://testnas.local/photos',
      share: 'Photos',
      why: 'serverTooOld',
    },
  },
  // A move of a folder the server lists a second time, as a link beside it.
  'folders_may_be_links-same-folder': {
    operationType: 'move',
    error: {
      type: 'folders_may_be_links',
      path: '/Volumes/Photos/album',
      volumeId: 'smb://testnas.local/photos',
      share: 'Photos',
      why: 'sameFolder',
      sameAs: 'album link',
    },
  },
  // A move off a share Cmdr has no password for.
  'folders_may_be_links-sign-in': {
    operationType: 'move',
    error: {
      type: 'folders_may_be_links',
      path: '/Volumes/Photos/album',
      volumeId: 'smb://testnas.local/photos',
      share: 'Photos',
      why: 'signInNeeded',
    },
  },
  // A trash of `/Users`, which holds the home folder.
  'home_folder-holds': {
    operationType: 'trash',
    error: { type: 'home_folder', path: '/Users', relation: 'holdsHome', action: 'delete' },
  },
  // A move of the home folder onto an external drive.
  'home_folder-move': {
    operationType: 'move',
    error: { type: 'home_folder', path: '/Users/test_user_11', relation: 'isHome', action: 'move' },
  },
  // A move of `/Users`, which holds the home folder.
  'home_folder-move-holds': {
    operationType: 'move',
    error: { type: 'home_folder', path: '/Users', relation: 'holdsHome', action: 'move' },
  },
  // F2 on the home folder.
  'home_folder-rename': {
    operationType: 'move',
    error: { type: 'home_folder', path: '/Users/test_user_11', relation: 'isHome', action: 'rename' },
  },
  // F2 on `/Users`.
  'home_folder-rename-holds': {
    operationType: 'move',
    error: { type: 'home_folder', path: '/Users', relation: 'holdsHome', action: 'rename' },
  },
  'files_too_large_for_filesystem-single': {
    operationType: 'copy',
    error: {
      type: 'files_too_large_for_filesystem',
      filesystem: 'fat32',
      maxSize: 4_294_967_295,
      files: [{ name: '2026-07-14_test-harbor-sunrise-photo-session.braw', size: 92_341_338_112 }],
      totalCount: 1,
    },
  },
}
