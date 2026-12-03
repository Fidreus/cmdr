/**
 * What the site says about Cmdr's SMB speed against macOS's own client, in one place, so the landing tour and
 * `/features` can't drift apart again. Every number here comes from the measured, dated note
 * `docs/notes/smb-vs-macos-bench-2026-12-03.md`; change the copy only together with a re-measurement there. The
 * listings in `brand/listings/` can't import this, so they carry the same sentence by hand and point at the note.
 */

/** The ratio range the claim quotes: the slowest and fastest of the measured jobs the sentence names. */
export const smbSpeedup = { low: 8, high: 40 }

/** The one-sentence claim, for copy that introduces Cmdr's SMB client. */
export const smbSpeedClaim = `Cmdr has its own SMB client: on a NAS, it lists folders and copies small files ${smbSpeedup.low}–${smbSpeedup.high}x faster than macOS does, and copies within a share stay on the server.`
