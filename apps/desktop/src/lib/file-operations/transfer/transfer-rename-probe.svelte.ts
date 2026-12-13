/**
 * "Does a move within the local disk rename in place here?" for `TransferDialog` (#1949).
 *
 * A move whose sources share the destination's filesystem takes the backend's rename
 * engine, which builds its tree from the sources and never reads a scan preview. So on a
 * yes the dialog starts no preview (it was 19 s for 200,000 files, with the move waiting
 * on it) and confirms with `previewId: null`, as it does for a same-volume move on a NAS.
 *
 * The backend answers (`localMoveIsRename`, `crates/cmdr-operations/src/rename_probe.rs`)
 * from the folders HOLDING the sources, one per distinct parent, so a 200,000-file
 * selection crosses IPC as one path. The answer is a hint, ❌ never the engine's choice:
 * the move still picks its engine per source, and a move that turns out to cross
 * filesystems walks for itself. Any doubt answers `false`, which keeps the scan.
 *
 * Asked only while both ends are the local disk (`root`), whatever the toggle says, so a
 * flip from Copy to Move needs no new round trip. Re-asked, debounced, as the destination
 * changes; the last answer stays until a newer one lands, and a confirm asks afresh
 * (`checkNow`), so what it dispatches never rests on an answer for an older path.
 *
 * Mirrors `transfer-dest-exists.svelte.ts`: getter deps, state read through getters, and
 * the internal `$effect` lands in the dialog's effect context because it's created at
 * component init.
 */

import { localMoveIsRename } from '#lib/tauri-commands/index.js'
import { parentOrRoot } from '#lib/path/grammar.js'
import { createDebounce, withTimeout } from '#lib/utils/timing.js'

/** How long the person has to pause typing before the destination gets asked about. */
const RENAME_PROBE_DEBOUNCE_MS = 300

/** The frontend half of the two-layer timeout (the backend gives up at 2 s): the mount and a
 *  confirm wait on this answer, so a stuck IPC must never hold them. Past it, "no": the scan. */
const RENAME_PROBE_TIMEOUT_MS = 1500

export interface TransferRenameProbeDeps {
  /** Whether both ends are the local disk (`root`) and this isn't rename mode: the only case asked about. */
  getApplies: () => boolean
  /** The sources (static prop). */
  getSourcePaths: () => string[]
  /** The destination folder, as the move would take it (volume-relative, `~` allowed). */
  getTargetPath: () => string
  /** Whether the dialog is being destroyed (a late answer no-ops once torn down). */
  getDestroyed: () => boolean
}

/** The distinct folders holding `sourcePaths`, in first-seen order. Paths sharing their text
 *  up to the last `/` share a parent, so the grammar runs once per such group: 200,000
 *  siblings cost one `parentOrRoot`, not 200,000 (that was ~140 ms under Vitest). */
function holdingFolders(sourcePaths: readonly string[]): string[] {
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- a local scratch map inside one call, never rendered
  const byPrefix = new Map<string, string>()
  for (const path of sourcePaths) {
    // eslint-disable-next-line cmdr/no-raw-path-arithmetic -- only a grouping KEY, never used as a path: `parentOrRoot` names the folder
    const slash = path.lastIndexOf('/')
    const prefix = slash < 0 ? path : path.slice(0, slash)
    if (!byPrefix.has(prefix)) byPrefix.set(prefix, parentOrRoot(path))
  }
  return [...new Set(byPrefix.values())]
}

export function createTransferRenameProbe(deps: TransferRenameProbeDeps) {
  let renames = $state(false)
  // Only the newest probe may write `renames`.
  let seq = 0
  let folders: string[] | null = null

  async function run(): Promise<void> {
    const mine = ++seq
    if (!deps.getApplies()) {
      renames = false
      return
    }
    folders ??= holdingFolders(deps.getSourcePaths())
    const answer = await withTimeout(localMoveIsRename(folders, deps.getTargetPath()), RENAME_PROBE_TIMEOUT_MS, false)
    if (mine !== seq || deps.getDestroyed()) return
    renames = answer
  }

  const debounced = createDebounce(() => void run(), RENAME_PROBE_DEBOUNCE_MS)

  $effect(() => {
    void deps.getApplies()
    void deps.getTargetPath()
    debounced.call()
  })

  return {
    /** The latest answer: `true` when the move renames in place. `false` until asked, and whenever it doesn't apply. */
    get renames() {
      return deps.getApplies() && renames
    },
    /** Asks now for the current destination, dropping a pending debounced ask. */
    checkNow(): Promise<void> {
      debounced.cancel()
      return run()
    },
    /** Cancels a pending debounced ask (call on dialog destroy). */
    cancel() {
      debounced.cancel()
    },
  }
}
