// Icon fetching and cache management

import { commands, type CustomFolderIconId } from '#lib/ipc/bindings.js'
import { forwardIpc } from './ipc-types'

export type { CustomFolderIconId }

/**
 * Gets icon data URLs for the requested icon IDs.
 * @param iconIds - Array of icon IDs like "ext:jpg", "dir", "symlink"
 * @param useAppIconsForDocuments - Whether to use app icons as fallback for documents
 * @returns Map of icon_id -> base64 WebP data URL, with timeout flag
 */
export const getIcons = forwardIpc(() => commands.getIcons)

/**
 * Refreshes icons for a directory listing.
 * Fetches icons in parallel for directories (by path) and extensions.
 * @param directoryPaths - Array of directory paths to fetch icons for
 * @param extensions - Array of file extensions (without dot)
 * @param useAppIconsForDocuments - Whether to use app icons as fallback for documents
 * @returns Map of icon_id -> base64 WebP data URL, with timeout flag
 */
export const refreshDirectoryIcons = forwardIpc(() => commands.refreshDirectoryIcons)

/**
 * Detects which of the given VISIBLE directory paths carry a Finder custom icon,
 * returning the `path:{dir}` icon id for each plus whether macOS tints it with the
 * system accent. Called for visible directory rows so the bulk listing never pays
 * the `getxattr` per entry. Feed the ids into `getIcons` / `prefetchIcons` to fetch
 * the real icons.
 * @param directoryPaths - Directory paths of the visible rows
 * @returns One entry per folder that has a custom icon, with timeout flag
 */
export const getCustomFolderIconIds = forwardIpc(() => commands.getCustomFolderIconIds)

/**
 * Clears cached extension icons.
 * Called when the "use app icons for documents" setting changes.
 */
export const clearExtensionIconCache = forwardIpc(() => commands.clearExtensionIconCache)

/**
 * Clears cached directory icons (`dir`, `symlink-dir`, `path:*`, `pkg:*`, `special:*`)
 * from both the in-memory cache and the on-disk warm tier.
 * Called when the system theme or accent color changes.
 */
export const clearDirectoryIconCache = forwardIpc(() => commands.clearDirectoryIconCache)
