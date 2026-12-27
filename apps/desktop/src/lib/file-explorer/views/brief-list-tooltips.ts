/**
 * What a Brief row says on hover: a folder's size, under the details Brief has no column
 * for, and the full name where the column cuts it off.
 */

import type { FileEntry } from '../types'
import { escapeHtml } from '#lib/tooltip/tooltip.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { shownName } from '#lib/path/escape.js'
import { formatByteSizeTiered } from '#lib/units/index.js'
import { formatNumber } from '../selection/selection-info-utils'
import { buildDirSizeTooltip, rowDescription, wordResticSnapshot } from './full-list-utils'

export interface DirTooltipState {
  /** Whether a folder's size is in flux; asked only about folders. */
  isSizeUpdating: (file: FileEntry) => boolean
  /** The setting that warns when content and on-disk sizes differ. */
  showSizeMismatchWarning: boolean
}

/**
 * Build tooltip for a directory entry showing recursive size info, under a
 * restic snapshot row's host, tags, and paths, or a server's share row's
 * description (Brief has no Ext cell to show them in, so the hover is where
 * they live).
 */
export function buildDirTooltip(file: FileEntry, state: DirTooltipState): string | { html: string } | undefined {
  const sizeTip = buildDirSizeOnlyTooltip(file, state)
  const snapshotTip = file.resticMeta != null ? wordResticSnapshot(file.resticMeta) : (rowDescription(file) ?? '')
  if (snapshotTip === '') return sizeTip
  if (!sizeTip) return snapshotTip
  const sizeHtml = typeof sizeTip === 'object' ? sizeTip.html : escapeHtml(sizeTip)
  return { html: `${escapeHtml(snapshotTip).replaceAll('\n', '<br>')}<br><br>${sizeHtml}` }
}

function buildDirSizeOnlyTooltip(file: FileEntry, state: DirTooltipState): string | { html: string } | undefined {
  if (!file.isDirectory) return undefined
  const base = buildDirSizeTooltip(
    file.recursiveSize,
    file.recursivePhysicalSize,
    file.recursiveFileCount ?? 0,
    file.recursiveDirCount ?? 0,
    state.isSizeUpdating(file),
    formatByteSizeTiered,
    formatNumber,
    file.recursiveSizeComplete,
    file.recursiveSizeStale,
  )
  if (!base) return undefined

  // Prepend mismatch warning when applicable
  if (state.showSizeMismatchWarning && file.shownSize?.onDiskDiffers === true) {
    const baseHtml = typeof base === 'object' ? base.html : base
    return { html: tString('fileExplorer.dirSize.mismatchTooltipPrefix') + '<br><br>' + baseHtml }
  }

  return base
}

/** Build tooltip for the filename span: shows name when overflowing; for dirs, combines name with dir-size info. */
export function buildNameTooltip(
  file: FileEntry,
  state: DirTooltipState,
): { text?: string; html?: string; overflowOnly: true } {
  const name = shownName(file.name)
  if (!file.isDirectory) {
    return { text: name, overflowOnly: true }
  }
  const dirTip = buildDirTooltip(file, state)
  if (!dirTip) {
    return { text: name, overflowOnly: true }
  }
  const dirHtml = typeof dirTip === 'object' ? dirTip.html : escapeHtml(dirTip)
  return { html: `${escapeHtml(name)}<br><br>${dirHtml}`, overflowOnly: true }
}
