// Native drag event listeners. Typed `on*` wrappers over the `tauri-specta`
// drag events: the macOS drag-overlay events (`drag-image-size`,
// `drag-modifiers`), the drag-out-to-Finder session toasts
// (`drag-out-session-started`, `drag-out-session-complete`), and a drop from
// another app that carries file promises (`drag-payload-kind`,
// `promise-drop-*`, `src-tauri/src/drop_in/CLAUDE.md`).

import { type UnlistenFn } from '@tauri-apps/api/event'
import { commands, events, type DragPayloadKind } from '#lib/ipc/bindings.js'
import { listenEvent, listenVoidEvent } from './ipc-types'

/** The OS drag image's pixel dimensions, read on drag enter. */
export const onDragImageSize = listenEvent(() => events.dragImageSize)

/** Modifier-key state during a drag (alt / cmd / shift), emitted when it changes. */
export const onDragModifiers = listenEvent(() => events.dragModifiers)

/** A drag-out-to-Finder session's first fulfillment began (signs-of-life toast). */
export const onDragOutSessionStarted = listenEvent(() => events.dragOutSessionStarted)

/** A drag-out-to-Finder session drained, with the folded per-item outcome counts. */
export const onDragOutSessionComplete = listenEvent(() => events.dragOutSessionComplete)

/**
 * A drag out of the main window is over, however it ended, started or not (Windows,
 * `drag/platform/windows/drag_out.rs`).
 */
export const onDragOutEnded = listenVoidEvent(() => events.dragOutEnded)

/** What an incoming drag carries, read on drag enter (before wry's own enter event). */
export function onDragPayloadKind(handler: (kind: DragPayloadKind) => void): Promise<UnlistenFn> {
  return events.dragPayloadKind.listen((event) => {
    handler(event.payload.kind)
  })
}

/** A promise or image drop landed and the backend started receiving it. */
export const onPromiseDropStarted = listenEvent(() => events.promiseDropStarted)

/** A promised drop's files are on disk. */
export const onPromiseDropReady = listenEvent(() => events.promiseDropReady)

/** A promised drop produced no file. */
export const onPromiseDropFailed = listenEvent(() => events.promiseDropFailed)

/** Lets an unclaimed drop folder go (dialog cancelled, no target, refused). Never throws. */
export async function releasePromiseDrop(dropId: string): Promise<void> {
  try {
    await commands.releasePromiseDrop(dropId)
  } catch {
    // The startup sweep takes whatever this misses.
  }
}
