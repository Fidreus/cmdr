import type { TransferOperationType } from '../../types'

/** Each op's log word, exhaustive so a new op can't fall through to another's ("Delete" once named a sync). */
const LABELS: Record<TransferOperationType, string> = {
  copy: 'Copy',
  move: 'Move',
  delete: 'Delete',
  trash: 'Trash',
  archive_edit: 'Archive edit',
  compress: 'Compress',
  sync: 'Sync',
  attributes: 'Change attributes',
  tag: 'Rename tag',
}

/** Human-readable label for a transfer op, used in log lines. Log-only, so it
 *  deliberately skips the i18n catalog: logs are read by us, in English. */
export function transferOpLabel(op: TransferOperationType): string {
  return LABELS[op]
}
