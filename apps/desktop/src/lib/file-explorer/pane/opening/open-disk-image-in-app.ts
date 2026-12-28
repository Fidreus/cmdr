/**
 * "Open in app" on the screen for a disk image Cmdr can't read: it goes to its own app, which can
 * ask for a password or read a kind Cmdr doesn't know.
 */
import { lastName } from '#lib/path/grammar.js'
import { diskImageOf } from '../volume/archive-paths'
import { openWithDefaultAppOrExplain } from './default-app-open'

/** Opens the disk image `path` is at or inside, on the volume it lives on. */
export async function openDiskImageInApp(volumeId: string, path: string): Promise<void> {
  const image = diskImageOf(path)
  if (image === null) return
  await openWithDefaultAppOrExplain(volumeId, { path: image, name: lastName(image), isDirectory: false })
}
