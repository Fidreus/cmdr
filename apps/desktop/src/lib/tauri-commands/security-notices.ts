// The in-app notice for a refused access attempt (#457): a web page at the MCP server, a server
// reply refused for its signature, an update that isn't a genuine Cmdr release. The backend's
// gate decides what reaches the person and how often (`src-tauri/src/security_notices/`).

import { commands, events } from '#lib/ipc/bindings.js'
import { forwardIpc, listenEvent } from './ipc-types'

/**
 * Subscribe to `security-notice-raised`. One-shot per raise and NOT seeded: a refusal raised before
 * this window existed was for a moment that's gone.
 *
 * ⚠️ It reaches EVERY window. Subscribe from the main window only, or the settings window raises
 * its own copy of the toast.
 */
export const onSecurityNoticeRaised = listenEvent(() => events.securityNoticeRaised)

/**
 * The notices about launch raised before this window listened (agent grants off or set aside). Not draining: a
 * notice that also arrived as an event has the same toast id, so it replaces itself in place.
 */
export const takeLaunchSecurityNotices = forwardIpc(() => commands.takeLaunchSecurityNotices)
