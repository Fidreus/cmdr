/**
 * Reads the typed reason off a download or install that didn't go through. Pure, and ❌ never the message.
 */

import { failureOf } from '#lib/ipc/typed-failure.js'
import { serverRequestLogLevel } from '#lib/error-messages/server-request.js'
import { UpdateDownloadFailure } from './update-download-failure'
import { UpdateInstallFailure } from './update-install-failure'

/**
 * Who refused the download or the install because something arrived after the check: the organization's policy, or the
 * license (its end of updates, or the person's choice). `null`: neither, so it's a failure.
 */
export function lateRefusal(error: unknown): 'policy' | 'license' | null {
  const refusal = failureOf(UpdateDownloadFailure, error)?.type ?? failureOf(UpdateInstallFailure, error)?.type
  if (refusal === 'blockedByPolicy') return 'policy'
  return refusal === 'heldByLicense' ? 'license' : null
}

/**
 * A download the network or the tarball host's bad moment stopped follows the check's rule (`serverRequestLogLevel`).
 * A version the backend wouldn't fetch again (it wasn't genuine earlier this session) is info: the first refusal
 * already logged at error. Everything else stays at error: a signature mismatch, a disk failure, an install, and
 * untyped failures.
 */
export function downloadInstallLogLevel(error: unknown): 'info' | 'warn' | 'error' {
  const download = failureOf(UpdateDownloadFailure, error)
  if (download?.type === 'notGenuineEarlier') return 'info'
  return download?.type === 'request' ? serverRequestLogLevel(download.failure) : 'error'
}

/**
 * Whether the backend refused the update for its signature: the archive's, the bundle's, or the same version again.
 * The security notice tells the person in the moment (`#lib/security-notices`); this keeps the standing status saying
 * the same thing.
 */
export function isNotGenuine(error: unknown): boolean {
  const download = failureOf(UpdateDownloadFailure, error)?.type
  return (
    download === 'signatureMismatch' ||
    download === 'notGenuineEarlier' ||
    failureOf(UpdateInstallFailure, error)?.type === 'untrustedCodeSignature'
  )
}
