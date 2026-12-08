// "Open with"'s remembered "Send to" apps (macOS; `hasCapability('openWithRules')` gates the
// Settings card, as both are macOS's own Open with). The list rules, the file, and the Mac's
// answers are the backend's (`src-tauri/src/file_system/send_to/`); only the context menu adds an
// app. These are pass-throughs: a removal answers the list after, and `send-to-changed` tells
// every window.

import { commands, events, type SendToRefusal, type SendToView } from '#lib/ipc/bindings.js'
import { TypedFailure } from '#lib/ipc/typed-failure.js'
import type { UnlistenFn } from '@tauri-apps/api/event'
import { listenEvent, unwrapIpc } from './ipc-types'

export type { SendToRefusal, SendToView } from '#lib/ipc/bindings.js'

/** A removal the backend refused, still carrying the typed reason. Nothing was written. */
export class SendToRefused extends TypedFailure<SendToRefusal> {
  constructor(failure: SendToRefusal) {
    super(failure, `send to refused: ${failure.kind}`)
    this.name = 'SendToRefused'
  }
}

const throwRefused = (refusal: SendToRefusal): never => {
  throw new SendToRefused(refusal)
}

/** Every remembered app, most recently used first, with where each is now. `[]` when the backend can't answer. */
export async function sendToList(): Promise<SendToView[]> {
  try {
    return await commands.sendToList()
  } catch {
    return []
  }
}

/**
 * Forgets the app at `index`. Answers the list after.
 * @throws SendToRefused, carrying the typed reason (`.failure`).
 */
export const sendToRemove = unwrapIpc(() => commands.sendToRemove, throwRefused)

/** The whole new list after any change: a menu pick, or a removal from any window. */
export async function onSendToChanged(handler: (apps: SendToView[]) => void): Promise<UnlistenFn> {
  return listenEvent(() => events.sendToChanged)((payload) => {
    handler(payload.apps)
  })
}
