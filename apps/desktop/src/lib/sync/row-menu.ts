/**
 * The grid's right-click menu, as data for the house `Menu`: the row keys, so a mouse reaches
 * every action the keyboard has, each row showing its key (`commandId`). Pure.
 *
 * Decision/Why the house `Menu`, not a native popup: its rows act on the dialog's own session
 * (frontend-held cursor and selection over a backend window), it hangs off a modal soft dialog,
 * and a native one would need `cmdr-menu` context rows and a host round trip for each pick.
 */

import type { CommandId } from '#lib/commands/index.js'
import type { MenuSection } from '#lib/ui/menu-types.js'
import type { SyncRow } from '#lib/tauri-commands/sync.js'
import type { SyncKeyIntent } from './sync-keys'

export interface RowMenuPick {
  intent: SyncKeyIntent
  commandId: CommandId
}

export interface RowMenuWords {
  copyToRight: string
  copyToLeft: string
  delete: string
  skip: string
  reset: string
  reverse: string
  viewLeft: string
  viewRight: string
  compareByContent: string
}

/** A file on each side, so Compare by content has two to read: not a folder, a link, or a one-sided row. */
export function isFilePair(row: SyncRow): boolean {
  return row.left?.kind === 'file' && row.right?.kind === 'file'
}

/** The rows for a right-click on `row` (the cursor row; the selection rides along). */
export function rowMenuSections(row: SyncRow, words: RowMenuWords): MenuSection<RowMenuPick>[] {
  const file = (entry: SyncRow['left']): boolean => entry !== null && entry.kind !== 'dir'
  const pick = (
    value: keyof RowMenuWords,
    intent: SyncKeyIntent,
    commandId: CommandId,
    disabled = false,
  ): { value: string; label: string; data: RowMenuPick; disabled: boolean } => ({
    value,
    label: words[value],
    data: { intent, commandId },
    disabled,
  })
  return [
    {
      id: 'direction',
      items: [
        pick(
          'copyToRight',
          { kind: 'row', action: 'copyToRight' },
          'synchronizeFolders.copyToRight',
          row.left === null,
        ),
        pick('copyToLeft', { kind: 'row', action: 'copyToLeft' }, 'synchronizeFolders.copyToLeft', row.right === null),
        pick('delete', { kind: 'row', action: 'delete' }, 'synchronizeFolders.delete'),
        pick('reverse', { kind: 'row', action: 'reverse' }, 'synchronizeFolders.reverse'),
      ],
    },
    {
      id: 'plan',
      items: [
        pick('skip', { kind: 'row', action: 'skip' }, 'synchronizeFolders.skip'),
        pick('reset', { kind: 'row', action: 'reset' }, 'synchronizeFolders.resetAction', !row.userChanged),
      ],
    },
    {
      id: 'view',
      items: [
        pick('viewLeft', { kind: 'view', side: 'left' }, 'synchronizeFolders.viewLeft', !file(row.left)),
        pick('viewRight', { kind: 'view', side: 'right' }, 'synchronizeFolders.viewRight', !file(row.right)),
        // Only where there are two files to compare (equal or not): elsewhere it could never act.
        ...(isFilePair(row)
          ? [pick('compareByContent', { kind: 'compareFiles' }, 'synchronizeFolders.compareByContent')]
          : []),
      ],
    },
  ]
}
