import type { LicenseInfo, LicenseStatus, UpdateTerms } from '#lib/tauri-commands/index.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { formatLongDate } from '#lib/settings/format-utils.js'

export function getLicenseTypeLabel(licenseInfo: LicenseInfo | null): string {
  if (!licenseInfo) return tString('licensing.section.typePersonal')
  if (licenseInfo.licenseType === 'commercial_perpetual') return tString('licensing.section.typeCommercialPerpetual')
  if (licenseInfo.licenseType === 'commercial_subscription')
    return tString('licensing.section.typeCommercialSubscription')
  return tString('licensing.section.typePersonal')
}

/** A license date as words in the OS region's conventions, or the raw string when it isn't a date. */
export function formatLicenseDate(dateStr: string | null | undefined): string {
  if (!dateStr) return ''
  return formatLongDate(new Date(dateStr)) ?? dateStr
}

/** The last day of a license's updates (`YYYY-MM-DD`), as words. ❗ It's a day, not an instant: read as one, it would show the day before west of Greenwich. */
export function formatLastDay(day: string): string {
  const [year, month, date] = day.split('-').map(Number)
  // Noon, so a computer that changed time zones since Cmdr's date formatter was made still lands on the day.
  return formatLongDate(new Date(year, month - 1, date, 12)) ?? day
}

/** Until when updates are included, or null when nobody knows yet. */
export function getUpdatesText(terms: UpdateTerms | null): string | null {
  switch (terms?.window.kind) {
    case 'until':
      return tString('licensing.updates.includedUntil', { date: formatLastDay(terms.window.lastDay) })
    case 'forever':
      return tString('licensing.updates.includedForever')
    default:
      return null
  }
}

export function getStatusText(licenseStatus: LicenseStatus | null): string | null {
  if (!licenseStatus) return null
  if (licenseStatus.type === 'expired')
    return tString('licensing.section.statusExpiredOn', { date: formatLicenseDate(licenseStatus.expiredAt) })
  if (licenseStatus.type === 'commercial') {
    if (licenseStatus.licenseType === 'commercial_perpetual') {
      return licenseStatus.expiresAt
        ? tString('licensing.section.statusUpdatesUntil', { date: formatLicenseDate(licenseStatus.expiresAt) })
        : tString('licensing.section.statusActive')
    }
    return licenseStatus.expiresAt
      ? tString('licensing.section.statusValidUntil', { date: formatLicenseDate(licenseStatus.expiresAt) })
      : tString('licensing.section.statusActive')
  }
  return null
}
