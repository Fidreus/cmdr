/**
 * The refusal alert for a write into a read-only archive pane, worded by WHY it's read-only
 * (`isInsideANestedArchive`, the `nested` half of the rule that gates it): an archive inside another archive
 * gets its own words, since "only zip can be edited" is wrong for a zip in a zip. Shared by
 * `readOnlyRefusal` (rename, new folder, new file, delete) and the transfer destination guard
 * (paste, drop, copy / move into).
 */
import { tString } from '#lib/intl/messages.svelte.js'
import { isInsideANestedArchive } from '../volume/volume-capabilities'

export function readOnlyArchiveAlert(path: string): { title: string; message: string } {
  return isInsideANestedArchive(path)
    ? {
        title: tString('fileExplorer.readOnly.nestedArchiveTitle'),
        message: tString('fileExplorer.readOnly.nestedArchiveMessage'),
      }
    : {
        title: tString('fileExplorer.readOnly.archiveTitle'),
        message: tString('fileExplorer.readOnly.archiveMessage'),
      }
}
