/**
 * The way out of an NFS server-refusal screen (`nfsMountRefused`): the server turned this
 * Mac's mount away, and Cmdr's own NFS client often gets in where the mount can't, so the
 * screen's "Connect through Servers" takes the pane to the Servers list and opens the add
 * sheet on that server, NFS toggled, its export filled in.
 *
 * ❗ The server comes from the mount table (`NfsMountSource`, the share's `f_mntfromname`),
 * typed across IPC, ❌ never read out of the screen's words or asked of the server.
 */

import type { NfsMountSource } from '#lib/ipc/bindings.js'
import {
  openAddServerSheet,
  type AddedServer,
  type ConnectedPlace,
  type SmbHandOff,
} from '#lib/servers/open-sign-in.js'
import { getAppLogger } from '#lib/logging/logger.js'

const log = getAppLogger('servers')

/** Where each way the sheet can end lands, for the pane that showed the refusal. */
export interface NfsRefusalDeps {
  /** Takes the pane to the Servers list. */
  showServersList: () => void
  /** Puts the pane on the place an "Add and open" connected. */
  openPlace: (place: ConnectedPlace) => void
  /** Opens an SMB add's share list in the pane (the person flipped the toggle to SMB). */
  openSmbHandOff: (handOff: SmbHandOff) => void
  /** Selects the row an "Add" saved, once the Servers list lists it. */
  selectAddedServer: (serverId: string) => void
}

/**
 * The address the add sheet opens on: `nfs://<host><export>`, which its NFS form reads as the
 * host plus the export path, kept whole for the backend to split against the export list.
 * An IPv6 host goes in brackets, the way a URL spells one.
 */
export function nfsAddressOf(server: NfsMountSource): string {
  const host = server.host.includes(':') ? `[${server.host}]` : server.host
  return `nfs://${host}${server.export}`
}

/**
 * Takes the pane to the Servers list, then, when the mount table named the server, opens
 * the NFS add sheet on it. Resolves when the sheet closes, so the caller runs it detached;
 * ❗ it never rejects: a sheet that broke down is logged, and the pane stays on the list.
 */
export async function connectThroughServers(deps: NfsRefusalDeps, server: NfsMountSource | null): Promise<void> {
  deps.showServersList()
  if (!server) return
  try {
    await openAddServerSheet({
      prefill: nfsAddressOf(server),
      protocol: 'nfs',
      onSmbHandOff: (handOff) => {
        deps.openSmbHandOff(handOff)
      },
      onConnected: (place) => {
        deps.openPlace(place)
      },
      onAdded: (added: AddedServer) => {
        deps.selectAddedServer(added.serverId)
      },
    })
  } catch (error) {
    log.warn("Couldn't open the add sheet from an NFS refusal: {error}", { error })
  }
}
