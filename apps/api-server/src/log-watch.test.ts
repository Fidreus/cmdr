import { describe, expect, it } from 'vitest'
import { logWatchColumn, logWatchLines, parseLogWatch, readLogWatchColumn } from './log-watch'
import { renderErrorReportCard } from './email/error-report'

const section = {
  storms: [
    {
      site: 'mdns_sd::service_daemon:1234',
      level: 'debug',
      perMinuteAtTrip: 12,
      trippedAt: '2026-12-04T10:00:00Z',
      trips: 1,
      suppressedLines: 9322,
      ongoing: true,
    },
  ],
  thirdPartyErrors: [
    { target: 'reqwest::connect', count: 3 },
    { target: '<other>', count: 1 },
  ],
}

describe('parseLogWatch', () => {
  it('keeps the code locations and numbers it knows', () => {
    expect(parseLogWatch(section)).toEqual({
      storms: [{ site: 'mdns_sd::service_daemon:1234', perMinuteAtTrip: 12, suppressedLines: 9322, ongoing: true }],
      thirdPartyErrors: [
        { target: 'reqwest::connect', count: 3 },
        { target: '<other>', count: 1 },
      ],
    })
  })

  it('drops any entry whose name is not code-shaped, so prose never reaches a card', () => {
    const parsed = parseLogWatch({
      storms: [{ site: 'dns failed for /Users/test_user_1', perMinuteAtTrip: 1, suppressedLines: 1 }],
      thirdPartyErrors: [
        { target: 'hyper <b>', count: 1 },
        { target: 'hyper::proto', count: 2 },
      ],
    })
    expect(parsed).toEqual({ storms: [], thirdPartyErrors: [{ target: 'hyper::proto', count: 2 }] })
  })

  it('reads an absent, empty, or malformed section as none', () => {
    expect(parseLogWatch(undefined)).toBeNull()
    expect(parseLogWatch({ storms: [], thirdPartyErrors: [] })).toBeNull()
    expect(parseLogWatch({ storms: 'lots', thirdPartyErrors: [{ target: 'x', count: -1 }] })).toBeNull()
    expect(logWatchColumn('nope')).toBeNull()
    expect(readLogWatchColumn('{not json')).toBeNull()
  })

  it('round-trips through the column', () => {
    expect(readLogWatchColumn(logWatchColumn(section))).toEqual(parseLogWatch(section))
  })
})

describe('logWatchLines', () => {
  it('reads as one line per half', () => {
    const parsed = parseLogWatch(section)
    expect(parsed).not.toBeNull()
    if (!parsed) return
    expect(logWatchLines(parsed, (n) => `\`${n}\``)).toEqual([
      {
        label: 'Log storms',
        text: '`mdns_sd::service_daemon:1234` at 12 a minute, 9,322 lines held back, still going',
      },
      { label: 'Third-party errors', text: '`reqwest::connect` ×3, `<other>` ×1' },
    ])
  })

  it('lands in the digest card, escaped', () => {
    const html = renderErrorReportCard({
      id: 'ERR-A2345',
      kind: 'auto',
      appVersion: '0.70.0',
      osVersion: 'macOS 15.3.1',
      arch: 'aarch64',
      sizeBytes: 1000,
      userNote: null,
      email: null,
      downloadUrl: null,
      linkTtlHours: 24,
      card: null,
      logWatch: parseLogWatch(section),
    })
    expect(html).toContain('Log storms: mdns_sd::service_daemon:1234 at 12 a minute, 9,322 lines held back')
    expect(html).toContain('Third-party errors: reqwest::connect ×3, &lt;other&gt; ×1')
  })
})
