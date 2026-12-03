// Restricted-paths event listener. Typed `on*` wrapper over the `tauri-specta`
// `events.restrictedPathsChanged` helper. Carries the full sorted set of paths
// macOS TCC currently blocks Cmdr from reading.

import { events } from '#lib/ipc/bindings.js'
import { listenEvent } from './ipc-types'

/** The TCC-restricted path set changed; `paths` is the full sorted set. */
export const onRestrictedPathsChanged = listenEvent(() => events.restrictedPathsChanged)
