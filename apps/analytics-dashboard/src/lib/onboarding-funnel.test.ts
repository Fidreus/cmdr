import { describe, it, expect } from 'vitest'
import manifest from './server/settings-defaults.gen.json'
import type { SettingAdoption } from './server/settings-defaults.js'
import {
  discoveredFlags,
  dismissedFlags,
  flagReach,
  fdaReportedFrom,
  frictionFlags,
  fullDiskAccessCounts,
  fullDiskAccessStep,
  onboardingFunnel,
  onboardingStep,
  upgradeNudgeFlag,
} from './onboarding-funnel.js'

function setting(key: string, eligible: number, onDefault: number): SettingAdoption {
  return {
    key,
    kind: 'state',
    eligible,
    onDefault,
    defaultLabel: 'off',
    latestDefaultLabel: 'off',
    defaultMovedIn: null,
    values: [],
  }
}

describe('the funnel id list', () => {
  it('names only state keys the defaults manifest knows', () => {
    const stateKeys = new Set(manifest.stateKeys)
    const ids = [onboardingStep, ...discoveredFlags, ...frictionFlags, ...dismissedFlags, upgradeNudgeFlag].map(
      (f) => f.key,
    )
    for (const id of ids) expect(stateKeys.has(id), id).toBe(true)
    expect(new Set(ids).size).toBe(ids.length)
  })

  it('gives every flag its own readable label', () => {
    const labels = [onboardingStep, ...discoveredFlags, ...frictionFlags, ...dismissedFlags, upgradeNudgeFlag].map(
      (f) => f.label,
    )
    for (const label of labels) expect(label).toMatch(/^[A-Z]/)
    expect(new Set(labels).size).toBe(labels.length)
  })
})

describe('flagReach', () => {
  it('counts installs off the default as reached, over the installs whose build has the flag', () => {
    expect(flagReach([setting('onboarding.completed', 20, 5)], onboardingStep)).toMatchObject({
      eligible: 20,
      reached: 15,
      share: 0.75,
    })
  })

  it('has no share below five eligible installs', () => {
    expect(flagReach([setting('onboarding.completed', 4, 1)], onboardingStep)).toMatchObject({
      eligible: 4,
      reached: 3,
      share: null,
    })
  })

  it('is null when no build has the flag, never a zero', () => {
    expect(flagReach([], onboardingStep)).toBeNull()
    expect(flagReach([setting('onboarding.completed', 0, 0)], onboardingStep)).toBeNull()
  })
})

describe('onboardingFunnel', () => {
  it('sorts discovered hints by share, too-few-eligible ones last, and carries the capability caveat', () => {
    const funnel = onboardingFunnel(
      [
        setting('fileExplorer.quickFilterIntroSeen', 10, 8),
        setting('behavior.textEditorHintSeen', 10, 2),
        setting('network.firstTriggerDone', 3, 0),
        setting('behavior.adbHintDismissed', 10, 9),
      ],
      null,
    )
    expect(funnel.discovered.map((f) => [f.key, f.capabilityGated])).toEqual([
      ['behavior.textEditorHintSeen', true],
      ['fileExplorer.quickFilterIntroSeen', false],
      ['network.firstTriggerDone', false],
    ])
    expect(funnel.dismissed.map((f) => f.key)).toEqual(['behavior.adbHintDismissed'])
    expect(funnel.friction).toEqual([])
    expect(funnel.steps).toEqual([])
  })

  it('orders the steps the way onboarding runs: Full Disk Access first, then finishing', () => {
    const funnel = onboardingFunnel([setting('onboarding.completed', 20, 5)], { eligible: 10, granted: 6 })
    expect(funnel.steps.map((s) => [s.key, s.reached, s.eligible, s.share])).toEqual([
      ['fdaGranted', 6, 10, 0.6],
      ['onboarding.completed', 15, 20, 0.75],
    ])
  })

  it('drops the Full Disk Access step when no reporting build is out, or the Worker predates the read', () => {
    const settings = [setting('onboarding.completed', 20, 5)]
    expect(onboardingFunnel(settings, { eligible: 0, granted: 0 }).steps.map((s) => s.key)).toEqual([
      'onboarding.completed',
    ])
    expect(onboardingFunnel(settings, null).steps.map((s) => s.key)).toEqual(['onboarding.completed'])
  })

  it('has no Full Disk Access share below five eligible installs', () => {
    expect(onboardingFunnel([], { eligible: 4, granted: 4 }).steps).toMatchObject([
      { key: 'fdaGranted', reached: 4, eligible: 4, share: null },
    ])
  })
})

describe('fullDiskAccessCounts', () => {
  it('sums granted and eligible installs over the builds that report the real grant', () => {
    expect(
      fullDiskAccessCounts([
        { appVersion: '0.62.1', granted: true, installs: 3 },
        { appVersion: '0.62.1', granted: false, installs: 1 },
        { appVersion: '0.63.0', granted: true, installs: 2 },
      ]),
    ).toEqual({ eligible: 6, granted: 5 })
  })

  it('leaves out builds that sent the FDA gate state, which reads true for a declined grant', () => {
    expect(fdaReportedFrom).toBe('0.62.1')
    expect(
      fullDiskAccessCounts([
        { appVersion: '0.62.0', granted: true, installs: 50 },
        { appVersion: '0.9.0', granted: true, installs: 50 },
        { appVersion: '0.62.1-beta.1', granted: true, installs: 50 },
        { appVersion: '0.62.1', granted: false, installs: 2 },
      ]),
    ).toEqual({ eligible: 2, granted: 0 })
  })

  it('has a readable label of its own', () => {
    expect(fullDiskAccessStep).toMatchObject({ key: 'fdaGranted', label: 'Granted Full Disk Access' })
  })
})
