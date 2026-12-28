import { afterAll, beforeAll, expect, it } from 'vitest'
import { createTestHarness } from 'wrangler'
import { buildMultipart, validMeta } from './error-report-test-helpers'

/**
 * The daily limits in the REAL Worker, on the D1 workerd ships: `node:sqlite` proves what the SQL does
 * (`error-report-limits.test.ts`), this proves D1's API and dialect take it, `batch` and `json_each` included.
 */
const server = createTestHarness({
  workers: [
    {
      configPath: new URL('../../wrangler.toml', import.meta.url),
      secrets: { IP_HASH_PEPPER: 'test-pepper' },
    },
  ],
})

interface HarnessEnv {
  TELEMETRY_DB: D1Database
}

beforeAll(async () => {
  await server.listen()
  await server.getWorker<HarnessEnv>().applyD1Migrations('TELEMETRY_DB')
}, 60_000)

afterAll(async () => {
  await server.close()
})

it('keeps three full reports of one kind of error, then only counts', async () => {
  const answers: { status: number; body: unknown }[] = []
  for (const [i, id] of ['ERR-AB222', 'ERR-AB333', 'ERR-AB444', 'ERR-AB555'].entries()) {
    const meta = {
      ...validMeta,
      id,
      kind: 'auto',
      diagId: 'diag_11111111-1111-4111-8111-111111111111',
      errorSignatures: { entries: [{ signature: 'e_aaaaaaaaaa', count: 2 }], unsigned: 0 },
    }
    // Encoded here: the harness takes no `FormData` from Node.
    const encoded = new Response(buildMultipart(new Uint8Array([1, 2, 3]), meta))
    const answer = await server.fetch('/error-report', {
      method: 'POST',
      headers: {
        'content-type': encoded.headers.get('content-type') ?? '',
        // An address of its own, so the per-IP limiter (also a 429) stays out of it.
        'cf-connecting-ip': `192.0.2.${String(i + 1)}`,
      },
      body: await encoded.arrayBuffer(),
    })
    answers.push({ status: answer.status, body: await answer.json() })
  }
  expect(answers.map((answer) => answer.status)).toEqual([200, 200, 200, 429])
  expect(answers[3].body).toEqual({ error: expect.stringContaining('counted, not stored') as string })

  const env = await server.getWorker<HarnessEnv>().getEnv()
  const row = await env.TELEMETRY_DB.prepare(`SELECT signature, reports, errors FROM error_signatures`).first()
  expect(row).toEqual({ signature: 'e_aaaaaaaaaa', reports: 4, errors: 8 })
}, 60_000)
