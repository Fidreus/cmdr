import type { TransferOperationType } from '../write-operation-types'
import { w, type FriendlyErrorMessage } from './transfer-error-catalog'
import { pathHtml } from './path-html.js'

/**
 * Something took the name, or no answer may replace it. ❗ Has to hold wherever it comes from:
 * it may be a folder, a move may be half done (what moved isn't in its old place any more), and
 * what's there may be what somebody has just saved, so ❌ never advise deleting it.
 */
export function destinationExistsMessage(path: string, op: TransferOperationType): FriendlyErrorMessage {
  const variant = op === 'copy' || op === 'compress' ? 'copy' : op === 'move' || op === 'trash' ? 'move' : 'other'
  return {
    title: w('destinationExists.title'),
    message: w(`destinationExists.message.${variant}`, { path: pathHtml(path) }),
    suggestion: w('destinationExists.suggestion'),
  }
}
