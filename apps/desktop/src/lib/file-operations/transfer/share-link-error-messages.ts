/**
 * The refusals over links on a network share: folders nobody can tell from links, and links
 * their mount or their server would act through. The delete dialog shows the first ones too.
 * Composed like the rest of `transfer-error-messages.ts`, which calls in here.
 */
import type { WriteOperationError } from '#lib/file-explorer/types.js'
import type { LinkDoubt } from '#lib/ipc/bindings.js'
import { lastName, parentOrRoot } from '#lib/path/grammar.js'
import { withoutEscapes } from '#lib/path/escape.js'
import { escapeHtml } from '#lib/tooltip/tooltip.js'
import { w, type FriendlyErrorMessage } from './transfer-error-catalog'

/** The refusals over a link on a network share. `null` means "not one of mine". */
export function shareLinkMessage(error: WriteOperationError): FriendlyErrorMessage | null {
  switch (error.type) {
    case 'folders_may_be_links':
      return hiddenLinksMessage(error)
    case 'link_on_mount':
      return linkOnMountMessage(error)
    case 'link_acts_on_target':
      return linkActsOnTargetMessage(error)
    case 'link_leads_back':
      return linkLeadsBackMessage(error)
    default:
      return null
  }
}

/** Why nobody can tell a share's links from its folders, and what the person can do about it. */
export function hiddenLinksMessage(
  error: Extract<WriteOperationError, { type: 'folders_may_be_links' }>,
): FriendlyErrorMessage {
  if (error.why === 'sameFolder') {
    return {
      title: w('foldersMayBeLinks.sameFolder.title'),
      message: w('foldersMayBeLinks.sameFolder.message', {
        name: escapeHtml(withoutEscapes(lastName(error.path))),
        other: escapeHtml(error.sameAs ?? ''),
      }),
      suggestion: w('foldersMayBeLinks.sameFolder.suggestion'),
    }
  }
  const off = isSwitchedOff(error.why)
  return {
    title: w('foldersMayBeLinks.title'),
    message: w(`foldersMayBeLinks.message.${off ? 'switchedOff' : error.why}`, { share: escapeHtml(error.share) }),
    suggestion: w(`foldersMayBeLinks.suggestion.${off ? error.why : 'goOn'}`),
  }
}

/** Whether the person's own switch is why nobody can ask, so there's no going on. */
export function isSwitchedOff(why: LinkDoubt): why is 'switchedOffForShare' | 'switchedOffForAll' {
  return why === 'switchedOffForShare' || why === 'switchedOffForAll'
}

/** Whether connecting directly could get another answer: not where the server itself gave this one. */
export function connectingMayHelp(why: LinkDoubt): boolean {
  return why !== 'serverTooOld' && why !== 'sameFolder'
}

/** A link Cmdr left alone, since its mount would have acted on what it leads to. */
export function linkOnMountMessage(error: Pick<LinkOnMount, 'path' | 'share' | 'why'>): FriendlyErrorMessage {
  return {
    title: w('linkOnMount.title'),
    message: w('linkOnMount.message', {
      name: escapeHtml(withoutEscapes(lastName(error.path))),
      share: escapeHtml(error.share),
    }),
    suggestion: isSwitchedOff(error.why) ? w(`foldersMayBeLinks.suggestion.${error.why}`) : w('linkOnMount.suggestion'),
  }
}

/** A link its server acts through, over Cmdr's own connection too: no button does better. */
function linkActsOnTargetMessage(
  error: Extract<WriteOperationError, { type: 'link_acts_on_target' }>,
): FriendlyErrorMessage {
  return {
    title: w('linkOnMount.title'),
    message: w('linkActsOnTarget.message', { name: escapeHtml(withoutEscapes(lastName(error.path))) }),
    suggestion: w('linkActsOnTarget.suggestion'),
  }
}

type LinkOnMount = Extract<WriteOperationError, { type: 'link_on_mount' }>

function linkLeadsBackMessage(error: Extract<WriteOperationError, { type: 'link_leads_back' }>): FriendlyErrorMessage {
  const named = (path: string) => escapeHtml(withoutEscapes(lastName(path)))
  return {
    title: w('linkLeadsBack.title'),
    message: w('linkLeadsBack.message', {
      name: named(error.path),
      folder: named(parentOrRoot(error.path)),
      target: named(error.leadsTo),
    }),
    suggestion: w('linkLeadsBack.suggestion'),
  }
}
