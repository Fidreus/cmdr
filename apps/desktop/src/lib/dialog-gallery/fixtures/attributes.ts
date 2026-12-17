/**
 * Fixtures for `change-attributes` (`#lib/file-operations/attributes/ChangeAttributesDialog.svelte`).
 *
 * The dialog reads its selection through its `read` prop, which the app binds to the pane's
 * press; here it answers one of these overviews, the very shape the Rust summary sends. So each
 * state is what the dialog shows for that selection, and Change only closes the preview.
 */

import type { AttributesOverview, AttributesSummary } from '#lib/ipc/bindings.js'
import type { OverviewAnswer } from '#lib/file-operations/attributes/overview-read.js'

/** What the preview's read answers: an answer, or `reading` (never answers: the spinner). */
export interface ChangeAttributesFixture {
  answer: OverviewAnswer | 'reading'
}

function summary(fields: Partial<AttributesSummary>): AttributesSummary {
  return {
    unavailable: null,
    files: 1,
    folders: 0,
    links: 0,
    unreadable: 0,
    leftOut: 0,
    leftOutReason: null,
    canChangeMode: true,
    canChangeLocked: true,
    canChangeHidden: true,
    canChangeDos: false,
    modeOn: 0o644,
    modeMixed: 0,
    locked: 'off',
    hidden: 'off',
    dosReadOnly: null,
    dosHidden: 'off',
    dosSystem: 'off',
    dosArchive: 'off',
    anyHasAcl: false,
    anySystemLocked: false,
    homeFolder: null,
    ...fields,
  }
}

function read(fields: Partial<AttributesSummary>, rest: Partial<Omit<AttributesOverview, 'attributes'>> = {}) {
  const overview: AttributesOverview = {
    attributes: summary(fields),
    owner: { kind: 'one', name: 'test_user_1' },
    group: { kind: 'one', name: 'staff' },
    onlyName: null,
    ...rest,
  }
  return { answer: { kind: 'read', overview } } satisfies ChangeAttributesFixture
}

export const changeAttributesFixtures: Record<string, ChangeAttributesFixture | undefined> = {
  'one-file': read({}, { onlyName: 'Quarterly report.pdf' }),
  mixed: read({
    files: 3,
    folders: 2,
    links: 1,
    modeOn: 0o600,
    modeMixed: 0o155,
    hidden: 'mixed',
    anyHasAcl: true,
  }),
  specials: read(
    { files: 0, folders: 1, modeOn: 0o2775 },
    { onlyName: 'Shared projects', group: { kind: 'one', name: 'test_group' } },
  ),
  'lock-out': read({ files: 4, folders: 2, modeOn: 0o755 }),
  'home-folder': read({ files: 0, folders: 1, modeOn: 0o700, homeFolder: 'isHome' }, { onlyName: 'test_user_1' }),
  'linux-mode-only': read({
    files: 2,
    canChangeLocked: false,
    canChangeHidden: false,
    modeOn: 0o640,
    modeMixed: 0o004,
  }),
  'smb-share': read(
    {
      files: 2,
      folders: 1,
      canChangeMode: false,
      canChangeLocked: false,
      canChangeHidden: false,
      canChangeDos: true,
      dosReadOnly: 'mixed',
      dosArchive: 'on',
    },
    { owner: { kind: 'unknown' }, group: { kind: 'unknown' } },
  ),
  'smb-folders-only': read(
    {
      files: 0,
      folders: 2,
      canChangeMode: false,
      canChangeLocked: false,
      canChangeHidden: false,
      canChangeDos: true,
      dosReadOnly: null,
      dosHidden: 'mixed',
    },
    { owner: { kind: 'unknown' }, group: { kind: 'unknown' } },
  ),
  'fat-hidden-only': read({
    files: 2,
    folders: 1,
    canChangeMode: false,
    canChangeLocked: false,
    hidden: 'mixed',
  }),
  'left-out': read({ files: 2, leftOut: 1, leftOutReason: 'noPermissionsOnThisFilesystem', anySystemLocked: true }),
  exfat: read({ files: 0, unavailable: 'noPermissionsOnThisFilesystem' }),
  'os-mount': read({ files: 0, unavailable: 'throughOsMount' }),
  'only-links': read({ files: 0, links: 2 }),
  reading: { answer: 'reading' },
  'timed-out': { answer: { kind: 'failed', failure: { type: 'timedOut' } } },
}
