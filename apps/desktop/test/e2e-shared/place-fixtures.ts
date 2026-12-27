/**
 * The places `remote-edit-places.spec.ts` edits files on, beyond what the server specs already dial:
 * an NFS export and an S3 bucket. As in `server-fixtures.ts`, everything here goes around the app: a
 * shell in the NFS fixture's own container, and `curl`'s own request signing for S3.
 *
 * Only the Linux lane's container joins these stacks' Docker networks (`e2e-linux-fixtures.sh`), so
 * both answer `null` elsewhere.
 */

import { spawnSync } from 'child_process'
import { shellFixture, webdavFixture, SERVER_PASSWORD, SERVER_USERNAME } from './server-fixtures.js'

/** One place, from the spec's side. Paths are relative to its root. */
export interface PlaceFixture {
  label: string
  /** The host and port every app path on it carries. */
  authority: string
  /** The `connect_server` arguments that reach it. */
  connect: { target: Record<string, unknown>; secret: { secret: string; remember: boolean } | null }
  mkdir(rel: string): void
  writeFile(rel: string, data: string | Buffer): void
  readFile(rel: string): Buffer | null
  /** The names directly inside a folder, sorted. */
  list(rel: string): string[]
  remove(rel: string): void
  /** What a save has to keep of the file beside its bytes, as the server says it; `null` for nothing. */
  wears(rel: string): string | null
}

const autoReconnect = true

export function webdavPlace(): PlaceFixture {
  const server = webdavFixture()
  return {
    ...server,
    authority: `${server.host}:${String(server.port)}`,
    connect: {
      target: {
        protocol: 'webdav',
        displayName: 'WebDAV',
        url: server.addressFor('').replace(/\/+$/, '/'),
        username: SERVER_USERNAME,
        remoteRoot: '/',
        startFolder: null,
        autoReconnect,
      },
      secret: { secret: SERVER_PASSWORD, remember: false },
    },
    wears: () => null,
  }
}

const NFS_MODE = 0o664

export function nfsPlace(): PlaceFixture | null {
  const host = process.env.NFS_E2E_HOST
  if (host === undefined) return null
  const port = Number(process.env.NFS_E2E_PORT)
  // The export every client port may use (`nfs-servers/image/entrypoint.sh`).
  const exported = '/insecure'
  const shell = shellFixture({ host, port: 22, exportRoot: exported })
  return {
    ...shell,
    label: 'NFS',
    authority: `${host}:${String(port)}`,
    connect: {
      target: {
        protocol: 'nfs',
        displayName: 'NFS',
        host,
        port,
        export: exported,
        // `SERVER_USERNAME` in the container.
        uid: 1000,
        gid: 1000,
        otherGids: [],
        startFolder: null,
        autoReconnect,
      },
      secret: null,
    },
    writeFile: (rel, data) => {
      shell.writeFile(rel, data)
      shell.chmod(rel, NFS_MODE)
    },
    wears: (rel) => shell.modeOf(rel).toString(8),
  }
}

/** Public on purpose: the S3 fixtures' README. */
const S3_KEY_ID = 'GK00000000000000000000c0de'
const S3_SECRET = 'c0de'.repeat(16)

export function s3Place(): PlaceFixture | null {
  const host = process.env.S3_E2E_HOST
  if (host === undefined) return null
  const authority = `${host}:${String(process.env.S3_E2E_PORT)}`
  const endpoint = `http://${authority}`
  const bucket = 'cmdr-test'

  /** One signed request, answered with its status and body (its headers for a HEAD). */
  function s3(args: string[], pathAndQuery: string, body?: string | Buffer): { status: number; body: Buffer } {
    const signing = ['--aws-sigv4', 'aws:amz:us-east-1:s3', '--user', `${S3_KEY_ID}:${S3_SECRET}`]
    const data = body === undefined ? [] : ['--data-binary', '@-']
    const all = ['-s', '-w', '\n%{http_code}', ...signing, ...args, ...data, `${endpoint}/${bucket}${pathAndQuery}`]
    const result = spawnSync('curl', all, { input: body ?? '', timeout: 30_000 })
    if (result.error) throw result.error
    const split = result.stdout.lastIndexOf(0x0a)
    return { status: Number(result.stdout.subarray(split + 1).toString()), body: result.stdout.subarray(0, split) }
  }
  const keyPath = (rel: string): string => `/${rel.split('/').map(encodeURIComponent).join('/')}`
  function expectOk(answer: { status: number; body: Buffer }, what: string): Buffer {
    if (answer.status >= 300) throw new Error(`${what} answered ${String(answer.status)}: ${answer.body.toString()}`)
    return answer.body
  }
  function keysUnder(rel: string): string[] {
    const query = `?list-type=2&prefix=${encodeURIComponent(`${rel}/`)}`
    const listing = expectOk(s3([], query), `listing ${rel}`).toString('utf-8')
    return [...listing.matchAll(/<Key>([^<]*)<\/Key>/g)].map((match) => match[1])
  }

  return {
    label: 'S3',
    authority,
    connect: {
      target: {
        protocol: 's3',
        displayName: 'S3',
        provider: { kind: 'other', endpoint, region: null, pathStyle: true },
        accessKeyId: S3_KEY_ID,
        bucket,
        autoReconnect,
      },
      secret: { secret: S3_SECRET, remember: false },
    },
    // A folder is what its keys say.
    mkdir: () => undefined,
    writeFile: (rel, data) => {
      const worn = ['-H', 'content-type: text/x-site-conf', '-H', 'x-amz-tagging: team=web']
      expectOk(s3(['-X', 'PUT', ...worn], keyPath(rel), data), `PUT ${rel}`)
    },
    readFile: (rel) => {
      const answer = s3([], keyPath(rel))
      return answer.status === 404 ? null : expectOk(answer, `GET ${rel}`)
    },
    list: (rel) =>
      keysUnder(rel)
        .map((key) => key.slice(rel.length + 1))
        .filter((name) => name !== '')
        .sort(),
    remove: (rel) => {
      for (const key of keysUnder(rel)) expectOk(s3(['-X', 'DELETE'], keyPath(key)), `DELETE ${key}`)
    },
    wears: (rel) => {
      const headers = expectOk(s3(['-I'], keyPath(rel)), `HEAD ${rel}`).toString('utf-8')
      const type = /^content-type: *(.*?)\r?$/im.exec(headers)?.[1] ?? ''
      const tags = expectOk(s3([], `${keyPath(rel)}?tagging=`), `the tags of ${rel}`).toString('utf-8')
      return `${type}, ${/<Key>(.*?)<\/Key>/.exec(tags)?.[1] ?? 'no tag'}`
    },
  }
}
