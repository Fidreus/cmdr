/**
 * A loopback TCP proxy a spec puts between the app and a fixture server, so it can take the server
 * away and bring it back. ❌ Never stop or pause the fixture's container for that: other lanes and
 * worktrees lease the same one.
 */

import net from 'net'

export interface CuttableProxy {
  /** What the app dials, on 127.0.0.1. */
  port: number
  /** Drops every connection, and refuses new ones until `restore`. */
  cut(): void
  restore(): void
  close(): Promise<void>
}

export async function startCuttableProxy(host: string, port: number): Promise<CuttableProxy> {
  const sockets = new Set<net.Socket>()
  let isCut = false
  const track = (socket: net.Socket): void => {
    sockets.add(socket)
    // A cut ends in resets on both sides; the app's own words about it are what a spec reads.
    socket.on('error', () => socket.destroy())
    socket.on('close', () => sockets.delete(socket))
  }
  const server = net.createServer((fromApp) => {
    track(fromApp)
    if (isCut) {
      fromApp.destroy()
      return
    }
    const toServer = net.connect(port, host)
    track(toServer)
    fromApp.pipe(toServer).pipe(fromApp)
    fromApp.on('close', () => toServer.destroy())
    toServer.on('close', () => fromApp.destroy())
  })
  const dropAll = (): void => {
    for (const socket of sockets) socket.destroy()
  }
  await new Promise<void>((resolve, reject) => {
    server.once('error', reject)
    server.listen(0, '127.0.0.1', resolve)
  })
  const address = server.address()
  if (address === null || typeof address === 'string') throw new Error('the proxy has no port')
  return {
    port: address.port,
    cut: () => {
      isCut = true
      dropAll()
    },
    restore: () => {
      isCut = false
    },
    close: () =>
      new Promise((resolve) => {
        server.close(() => {
          resolve()
        })
        dropAll()
      }),
  }
}
