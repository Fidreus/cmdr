/**
 * Licenses we hand out rather than sell: evaluations for a prospect on a work machine, free seats
 * for partner companies, thank-yous for testimonials and bug reports, and customer-service
 * recovery. `POST /admin/generate` mints one, `POST /admin/revoke` kills it, and
 * `PUT /admin/licenses/:transactionId/updates-until` changes until when it gets updates.
 *
 * A manual license has no Paddle transaction behind it, so the `license_issuance` row IS the
 * license: `/validate` reads its type, organization, expiry, and revocation (see `licensing.ts`).
 * That's why the row is written before the code can reach anyone, and why minting refuses to
 * proceed without a note: a free license nobody can explain later is worse than no record.
 *
 * Both routes take `ADMIN_API_TOKEN`, like every other admin route.
 */

import { Hono } from 'hono'
import {
  generateManualTransactionId,
  generateShortCode,
  isPaddleTransactionId,
  isValidShortCode,
  licenseTypes,
  mintLicenseKey,
  type LicenseType,
  type StoredLicense,
} from './license'
import { mintingSigner } from './signing-keys'
import {
  findManualLicenseByCode,
  ledgerStoresUpdateWindows,
  loadManualLicense,
  markIssuanceDelivered,
  recordManualLicense,
  revokeManualLicense,
  updateManualWindow,
  type ManualLicenseRecord,
} from './license-issuance'
import { defaultUpdatesUntil, isCalendarDate } from './update-window'
import { sendLicenseEmail } from '../email/license'
import { verifyAdminAuth } from '../admin-auth'
import {
  type Bindings,
  isValidEmail,
  isValidLicenseType,
  maxLicenseNoteLength,
  maxOrganizationNameLength,
  redactEmail,
} from '../types'

const manualLicenses = new Hono<{ Bindings: Bindings }>()

const maxCustomerNameLength = 200

interface MintRequest {
  email: string
  customerName: string
  licenseType: LicenseType
  organizationName: string | null
  /** ISO 8601, or null for a perpetual license. */
  expiresAt: string | null
  /**
   * ISO 8601, never in the future. Normally now; a replacement for a purchase carries the ORIGINAL
   * purchase date, since "updates for a year after purchase" will read it off the key.
   */
  issuedAt: string | null
  /** `YYYY-MM-DD`, null for forever, or undefined for the default (`defaultUpdatesUntil`). */
  updatesUntil: string | null | undefined
  note: string
  sendEmail: boolean
}

interface MintBody {
  email?: unknown
  customerName?: unknown
  type?: unknown
  organizationName?: unknown
  expiresAt?: unknown
  issuedAt?: unknown
  updatesUntil?: unknown
  note?: unknown
  sendEmail?: unknown
}

manualLicenses.post('/admin/generate', async (c) => {
  const unauthorized = await verifyAdminAuth(c)
  if (unauthorized) return unauthorized

  const parsed = parseMintRequest(await c.req.json<MintBody>())
  if (!parsed.ok) return c.json({ error: parsed.message }, 400)
  const request = parsed.request

  const transactionId = generateManualTransactionId()
  const shortCode = generateShortCode()
  const now = new Date()
  const issuedAt = request.issuedAt ?? now.toISOString()

  const window = await planUpdateWindow(c.env.TELEMETRY_DB, request, issuedAt)
  if ('message' in window) return c.json({ error: window.message }, window.status)

  const fullKey = await mintLicenseKey(
    {
      email: request.email,
      transactionId,
      issuedAt,
      type: request.licenseType,
      organizationName: request.organizationName ?? undefined,
      shortCode,
      // Signed in, so the app holds the license to this date with no server to ask.
      expiresAt: request.expiresAt ?? undefined,
    },
    mintingSigner(c.env),
  )

  // Ledger first: a row with no key out in the world is invisible, while a key with no row
  // validates as invalid, which hands someone a license that silently doesn't work.
  await recordManualLicense(c.env.TELEMETRY_DB, {
    transactionId,
    shortCode,
    licenseType: request.licenseType,
    customerEmail: request.email,
    organizationName: request.organizationName,
    expiresAt: request.expiresAt,
    note: request.note,
    issuedAt,
    now,
    updateWindow: window.stored,
  })

  const stored: StoredLicense = { fullKey, organizationName: request.organizationName ?? undefined }
  await c.env.LICENSE_CODES.put(shortCode, JSON.stringify(stored))

  const minted = {
    code: shortCode,
    // The key itself, for a reply written by hand: it activates without our server.
    fullKey,
    transactionId,
    type: request.licenseType,
    organizationName: request.organizationName,
    expiresAt: request.expiresAt,
    issuedAt,
    updatesUntil: window.until,
  }
  console.log('Minted a manual license for', redactEmail(request.email), '-', request.note)

  if (!request.sendEmail) return c.json({ ...minted, emailed: false })

  try {
    await sendLicenseEmail({
      to: request.email,
      customerName: request.customerName,
      licenses: [{ shortCode, fullKey }],
      productName: c.env.PRODUCT_NAME,
      supportEmail: c.env.SUPPORT_EMAIL,
      smtp2goApiKey: c.env.SMTP2GO_API_KEY,
      organizationName: request.organizationName ?? undefined,
      licenseType: request.licenseType,
      expiresAt: request.expiresAt ?? undefined,
      // Without one the email says "one year", which is only true of a year that starts today.
      updatesUntil: window.until === defaultUpdatesUntil(now.toISOString()) ? undefined : window.until,
      issuedManually: true,
    })
  } catch (error) {
    // The license exists and works; only the delivery didn't. Say so, and hand the code back so
    // the caller can pass it on by hand rather than minting a second one.
    console.error('Manual license email rejected:', error instanceof Error ? error.message : String(error))
    return c.json({ ...minted, emailed: false, error: 'email_not_sent' }, 502)
  }

  await markIssuanceDelivered(c.env.TELEMETRY_DB, transactionId, new Date())
  return c.json({ ...minted, emailed: true })
})

interface RevokeBody {
  transactionId?: unknown
  code?: unknown
}

manualLicenses.post('/admin/revoke', async (c) => {
  const unauthorized = await verifyAdminAuth(c)
  if (unauthorized) return unauthorized

  const body = await c.req.json<RevokeBody>()
  const found = await findLicenseToRevoke(body, c.env.TELEMETRY_DB)
  if ('message' in found) return c.json({ error: found.message }, found.status)
  const record = found.record

  if (record.revokedAt) {
    return c.json({ status: 'already_revoked', transactionId: record.transactionId, revokedAt: record.revokedAt })
  }

  const now = new Date()
  if (!(await revokeManualLicense(c.env.TELEMETRY_DB, record.transactionId, now))) {
    // Another call revoked it between our read and our write. Same outcome, so report it as such.
    return c.json({ status: 'already_revoked', transactionId: record.transactionId, revokedAt: null })
  }

  // Drop the short codes too, so the license can't be activated on a fresh machine while the
  // already-activated copies wait out their revalidation. Reinstating means minting a new license.
  for (const code of record.shortCodes) {
    await c.env.LICENSE_CODES.delete(code)
  }

  console.log('Revoked manual license', record.transactionId, '-', record.note ?? 'no note')
  return c.json({
    status: 'revoked',
    transactionId: record.transactionId,
    codes: record.shortCodes,
    organizationName: record.organizationName,
    note: record.note,
    revokedAt: now.toISOString(),
  })
})

const windowFormatMessage = 'The end of updates must be a date like 2027-12-31, or null for updates forever'
const noWindowColumnMessage = "The ledger can't store an update window yet: run migration 0037, then try again"

/**
 * Change one hand-issued license's update window: how David confirms or corrects the exemptions that
 * migration `0037` could only guess at (`scripts/license-windows.js`). Answers the window it replaced,
 * so a wrong one can be put back. A purchase is refused: its window is what was paid for.
 */
manualLicenses.put('/admin/licenses/:transactionId/updates-until', async (c) => {
  const unauthorized = await verifyAdminAuth(c)
  if (unauthorized) return unauthorized

  const transactionId = c.req.param('transactionId')
  if (isPaddleTransactionId(transactionId)) {
    return c.json({ error: 'That is a purchase: only a hand-issued license can be given another window' }, 400)
  }
  const { updatesUntil } = await c.req.json<{ updatesUntil?: unknown }>()
  // A missing window is refused too: ❌ only an explicit null may mean forever.
  if (updatesUntil !== null && !isCalendarDate(updatesUntil)) return c.json({ error: windowFormatMessage }, 400)

  const record = await loadManualLicense(c.env.TELEMETRY_DB, transactionId)
  if (!record) return c.json({ error: 'No manually issued license has that transaction id' }, 404)
  const least = defaultUpdatesUntil(record.issuedAt, record.expiresAt)
  // ISO dates compare as text.
  if (updatesUntil !== null && least !== undefined && updatesUntil < least) {
    return c.json({ error: `This license comes with updates until ${least}, so they can't end before that` }, 400)
  }
  if (!(await ledgerStoresUpdateWindows(c.env.TELEMETRY_DB))) return c.json({ error: noWindowColumnMessage }, 503)

  await updateManualWindow(c.env.TELEMETRY_DB, transactionId, updatesUntil)
  return c.json({ transactionId, previous: record.updatesUntil, updatesUntil })
})

/** Resolve the license a revoke request names, by short code or by manual transaction id. */
async function findLicenseToRevoke(
  body: RevokeBody,
  db: D1Database,
): Promise<{ record: ManualLicenseRecord } | { message: string; status: 400 | 404 }> {
  const { transactionId, code } = body
  if (typeof code === 'string' && code.length > 0) {
    if (typeof transactionId === 'string' && transactionId.length > 0) {
      return { message: 'Name either a code or a transactionId, not both', status: 400 }
    }
    const normalized = code.trim().toUpperCase()
    if (!isValidShortCode(normalized)) return { message: 'Invalid license code format', status: 400 }
    const record = await findManualLicenseByCode(db, normalized)
    return record ? { record } : { message: 'No manually issued license carries that code', status: 404 }
  }

  if (typeof transactionId !== 'string' || transactionId.length === 0) {
    return { message: 'Name the license to revoke, by code or transactionId', status: 400 }
  }
  if (isPaddleTransactionId(transactionId)) {
    // Revoking here would do nothing: `/validate` resolves a `txn_` id against Paddle and never
    // reads `revoked_at`. Saying so beats a success that leaves the license working.
    return { message: 'That is a Paddle license: cancel or refund it in Paddle instead', status: 400 }
  }
  const record = await loadManualLicense(db, transactionId)
  return record ? { record } : { message: 'No manually issued license has that transaction id', status: 404 }
}

function parseMintRequest(body: MintBody): { ok: true; request: MintRequest } | { ok: false; message: string } {
  const { email, note } = body
  if (typeof email !== 'string' || !isValidEmail(email)) {
    return { ok: false, message: 'Invalid email format' }
  }
  if (typeof note !== 'string' || note.trim().length === 0) {
    return { ok: false, message: 'A note is required: say who this license is for and why' }
  }
  if (note.length > maxLicenseNoteLength) {
    return { ok: false, message: `Note must be at most ${String(maxLicenseNoteLength)} characters` }
  }

  const optional = parseOptionalFields(body)
  if ('message' in optional) return { ok: false, message: optional.message }

  const licenseType = resolveLicenseType(body.type, optional.expiresAt)
  if (typeof licenseType !== 'string') return { ok: false, message: licenseType.message }

  return {
    ok: true,
    request: {
      email,
      customerName: optional.customerName,
      licenseType,
      organizationName: optional.organizationName,
      expiresAt: optional.expiresAt,
      issuedAt: optional.issuedAt,
      updatesUntil: optional.updatesUntil,
      note: note.trim(),
      sendEmail: body.sendEmail === true,
    },
  }
}

function parseOptionalFields(
  body: MintBody,
):
  | Pick<MintRequest, 'customerName' | 'organizationName' | 'expiresAt' | 'issuedAt' | 'updatesUntil'>
  | { message: string } {
  const { customerName, organizationName } = body

  if (customerName !== undefined && (typeof customerName !== 'string' || customerName.length > maxCustomerNameLength)) {
    return { message: `Customer name must be a string of at most ${String(maxCustomerNameLength)} characters` }
  }
  if (
    organizationName !== undefined &&
    (typeof organizationName !== 'string' || organizationName.length > maxOrganizationNameLength)
  ) {
    return { message: `Organization name must be a string of at most ${String(maxOrganizationNameLength)} characters` }
  }

  const expiresAt = parseExpiresAt(body.expiresAt)
  if ('message' in expiresAt) return expiresAt
  const issuedAt = parseIssuedAt(body.issuedAt)
  if ('message' in issuedAt) return issuedAt
  const { updatesUntil } = body
  if (updatesUntil !== undefined && updatesUntil !== null && !isCalendarDate(updatesUntil)) {
    return { message: windowFormatMessage }
  }

  return {
    customerName: typeof customerName === 'string' && customerName.length > 0 ? customerName : 'there',
    organizationName: typeof organizationName === 'string' ? organizationName : null,
    expiresAt: expiresAt.value,
    issuedAt: issuedAt.value,
    updatesUntil,
  }
}

/**
 * The window to mint with (the one asked for, or the default) and how the ledger row keeps it. Runs
 * before anything is written: a ledger without the column would read the row back as the default, so
 * any other window is refused then, rather than turning a "forever" into a year.
 */
async function planUpdateWindow(
  db: D1Database,
  request: Pick<MintRequest, 'updatesUntil' | 'expiresAt'>,
  issuedAt: string,
): Promise<
  { until: string | null; stored: { until: string | null } | 'not_stored' } | { message: string; status: 400 | 503 }
> {
  const byDefault = defaultUpdatesUntil(issuedAt, request.expiresAt)
  if (byDefault === undefined) {
    return { message: "Issue date is out of range, so a year of updates can't be counted", status: 400 }
  }
  const until = request.updatesUntil === undefined ? byDefault : request.updatesUntil
  // ISO dates compare as text.
  if (until !== null && until < issuedAt.slice(0, 10)) {
    return { message: 'Updates would end before the issue date', status: 400 }
  }
  if (await ledgerStoresUpdateWindows(db)) return { until, stored: { until } }
  if (until === byDefault) return { until, stored: 'not_stored' }
  return { message: noWindowColumnMessage, status: 503 }
}

/**
 * An optional expiry, refused in the past. It counts against NOW, not against a backdated issue
 * date: a replacement whose original term already ran out would be born expired.
 */
function parseExpiresAt(expiresAt: unknown): { value: string | null } | { message: string } {
  if (expiresAt === undefined || expiresAt === null) return { value: null }
  if (typeof expiresAt !== 'string') return { message: 'Expiry must be an ISO 8601 date string' }
  const parsed = Date.parse(expiresAt)
  if (Number.isNaN(parsed)) return { message: 'Expiry must be an ISO 8601 date string' }
  if (parsed <= Date.now()) return { message: 'Expiry is in the past, so the license would be born expired' }
  return { value: new Date(parsed).toISOString() }
}

/**
 * An optional backdated issue date. Refused in the future: a key "issued" next month would push a
 * purchase-anchored window (like a year of updates) past what was bought. No floor, so a typo'd
 * year is the caller's to catch: the mint script prints the date back.
 */
function parseIssuedAt(issuedAt: unknown): { value: string | null } | { message: string } {
  if (issuedAt === undefined || issuedAt === null) return { value: null }
  if (typeof issuedAt !== 'string') return { message: 'Issue date must be an ISO 8601 date string' }
  const parsed = Date.parse(issuedAt)
  if (Number.isNaN(parsed)) return { message: 'Issue date must be an ISO 8601 date string' }
  if (parsed > Date.now()) return { message: 'Issue date is in the future: a license is issued now or earlier' }
  return { value: new Date(parsed).toISOString() }
}

/**
 * The type follows the expiry, the way it does for a Paddle purchase: dated means subscription,
 * undated means perpetual. An explicit `type` is accepted only when it agrees, so nobody can mint
 * a "perpetual" license that stops working in March.
 */
function resolveLicenseType(type: unknown, expiresAt: string | null): LicenseType | { message: string } {
  const implied: LicenseType = expiresAt ? 'commercial_subscription' : 'commercial_perpetual'
  if (type === undefined) return implied
  if (typeof type !== 'string' || !isValidLicenseType(type)) {
    return { message: `Invalid license type. Must be one of: ${licenseTypes.join(', ')}` }
  }
  if (type !== implied) {
    return {
      message:
        type === 'commercial_perpetual'
          ? 'A perpetual license cannot have an expiry'
          : 'A subscription license needs an expiry',
    }
  }
  return type
}

export { manualLicenses }
