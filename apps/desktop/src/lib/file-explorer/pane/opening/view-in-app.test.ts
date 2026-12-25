/**
 * View in app (⌥F3): the View app a Cmdr rule names gets the file, and with no such app it does
 * exactly what Open in app does. A View app that's gone opens nothing and says so.
 *
 * `default-app-open.ts` is the real module, so the refusals below are the ones Open in app words.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import type { OpenPathError, ViewInAppOutcome } from '#lib/ipc/bindings.js'
import type { FileEntry } from '../../types'

const m = vi.hoisted(() => ({
  viewInApp: vi.fn(),
  openFile: vi.fn(),
  openFileIgnoringRules: vi.fn(),
  defaultAppName: vi.fn(),
  announceOpening: vi.fn(),
  announceOpeningUnnamed: vi.fn(),
  addToast: vi.fn(),
  copyReports: { count: 0 },
}))

/** Stands in for `OpenPathFailure`: a thrown value carrying the typed reason. */
class Refused extends Error {
  readonly failure: OpenPathError
  constructor(failure: OpenPathError) {
    super(failure.type)
    this.failure = failure
  }
}

vi.mock('#lib/tauri-commands/index.js', () => ({
  viewInApp: m.viewInApp,
  openFile: m.openFile,
  openFileIgnoringRules: m.openFileIgnoringRules,
  defaultAppName: m.defaultAppName,
  asOpenPathError: (error: unknown) => (error instanceof Refused ? error.failure : null),
}))
vi.mock('./opening-toast', () => ({
  announceOpening: m.announceOpening,
  announceOpeningUnnamed: m.announceOpeningUnnamed,
  copyReportCount: () => m.copyReports.count,
  OPENING_TOAST_ID: 'opening-file',
}))
vi.mock('#lib/ui/toast/index.js', () => ({ addToast: m.addToast }))
vi.mock(import('#lib/intl/messages.svelte.js'), async (importOriginal) => ({
  ...(await importOriginal()),
  tString: (key: string, params?: Record<string, unknown>) => `${key} ${JSON.stringify(params ?? {})}`,
}))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))

import { VIEW_STALL_TOAST_MS, viewInAppOrOpen } from './view-in-app'

const SOURCE = { volumeId: 'root', listingId: 'listing-1' }

function rowAt(path: string, isDirectory = false): FileEntry {
  return {
    name: path.slice(path.lastIndexOf('/') + 1),
    path,
    isDirectory,
    isSymlink: false,
    permissions: 0o644,
    owner: 'user',
    group: 'staff',
    iconId: 'file',
  }
}

const book = rowAt('/Users/test_user_10/book.epub')

beforeEach(() => {
  vi.clearAllMocks()
  m.viewInApp.mockResolvedValue('opened' satisfies ViewInAppOutcome)
  m.openFile.mockResolvedValue(undefined)
  m.announceOpening.mockResolvedValue(undefined)
  m.defaultAppName.mockResolvedValue('Test Reader')
})

afterEach(() => {
  vi.useRealTimers()
})

describe('a file whose rule names a View app', () => {
  it('goes there, with its volume and listing, and says it’s opening', async () => {
    await expect(viewInAppOrOpen(SOURCE, book)).resolves.toBe('opened')

    expect(m.viewInApp).toHaveBeenCalledExactlyOnceWith(book.path, 'root', 'listing-1')
    expect(m.openFile).not.toHaveBeenCalled()
    expect(m.announceOpeningUnnamed).toHaveBeenCalledExactlyOnceWith(book)
  })

  // Rust makes the read-only copy, so the row goes over though no app can open it where it sits.
  it('asks the backend about a row in an archive too, before any refusal', async () => {
    const packed = rowAt('/Users/test_user_10/books.zip/book.epub')

    await expect(viewInAppOrOpen(SOURCE, packed)).resolves.toBe('opened')

    expect(m.viewInApp).toHaveBeenCalledOnce()
    expect(m.addToast).not.toHaveBeenCalled()
  })

  // A small file's copy is made before the command answers, and its toast (or the password
  // prompt) has said how that went: “Opening…” after it would be old news.
  it('doesn’t say it’s opening once the copy’s outcome was told', async () => {
    m.viewInApp.mockImplementation(() => {
      m.copyReports.count += 1
      return Promise.resolve('opened' satisfies ViewInAppOutcome)
    })

    await expect(viewInAppOrOpen(SOURCE, rowAt('/Users/test_user_10/books.zip/book.epub'))).resolves.toBe('opened')

    expect(m.announceOpeningUnnamed).not.toHaveBeenCalled()
  })

  it('says it’s opening while a slow share takes its time', async () => {
    vi.useFakeTimers()
    let answer = (_outcome: ViewInAppOutcome): void => {}
    m.viewInApp.mockReturnValue(
      new Promise<ViewInAppOutcome>((resolve) => {
        answer = resolve
      }),
    )
    const viewing = viewInAppOrOpen(SOURCE, book)
    await vi.advanceTimersByTimeAsync(VIEW_STALL_TOAST_MS - 1)
    expect(m.announceOpeningUnnamed).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(1)
    expect(m.announceOpeningUnnamed).toHaveBeenCalledOnce()

    answer('opened')
    await viewing
  })
})

describe('a file with no View app', () => {
  beforeEach(() => {
    m.viewInApp.mockResolvedValue('noViewRule' satisfies ViewInAppOutcome)
  })

  it('opens the way Open in app does, its own toast included', async () => {
    await expect(viewInAppOrOpen(SOURCE, book)).resolves.toBe('opened')

    expect(m.openFile).toHaveBeenCalledExactlyOnceWith(book.path, 'root')
    expect(m.announceOpening).toHaveBeenCalledExactlyOnceWith(book, { ignoreRules: false })
    expect(m.announceOpeningUnnamed).not.toHaveBeenCalled()
  })

  it('refuses a file no app can reach the way Open in app does', async () => {
    const onPhone = rowAt('adb://R58M/sdcard/book.epub')

    await expect(viewInAppOrOpen({ volumeId: 'adb-r58m', listingId: 'listing-1' }, onPhone)).resolves.toBe(
      'refusedNotOnThisMac',
    )

    expect(m.openFile).not.toHaveBeenCalled()
    expect(m.addToast).toHaveBeenCalledOnce()
  })
})

it('opens a folder like Open in app, without asking: rules name files', async () => {
  const folder = rowAt('/Users/test_user_10/books', true)

  await viewInAppOrOpen(SOURCE, folder)

  expect(m.viewInApp).not.toHaveBeenCalled()
  expect(m.openFile).toHaveBeenCalledExactlyOnceWith(folder.path, 'root')
})

describe('a View app that’s gone', () => {
  interface MissingToast {
    message: string
    otherAppName: string | null
    onOpenOtherwise: () => void
  }

  beforeEach(() => {
    m.viewInApp.mockRejectedValue(
      new Refused({ type: 'ruleAppMissing', extension: 'epub', appName: 'Example Library' }),
    )
  })

  it('opens nothing, says which app, and names where Open in app goes', async () => {
    await expect(viewInAppOrOpen(SOURCE, book)).resolves.toBe('notOpened')

    expect(m.openFile).not.toHaveBeenCalled()
    const [, options] = m.addToast.mock.calls[0] as [unknown, { props: MissingToast }]
    expect(options).toMatchObject({ id: 'opening-file', level: 'warn', dismissal: 'persistent' })
    expect(options.props.message).toContain('fileExplorer.open.ruleAppMissing.viewMessage')
    expect(options.props.message).toContain('"appName":"Example Library"')
    // Open in app follows the rule's Open app, so the name does too.
    expect(m.defaultAppName).toHaveBeenCalledExactlyOnceWith(book.path, { ignoreRules: false })
    expect(options.props.otherAppName).toBe('Test Reader')
  })

  it('the button runs Open in app, whose rule still counts', async () => {
    await viewInAppOrOpen(SOURCE, book)
    const [, options] = m.addToast.mock.calls[0] as [unknown, { props: MissingToast }]

    options.props.onOpenOtherwise()

    await vi.waitFor(() => {
      expect(m.openFile).toHaveBeenCalledExactlyOnceWith(book.path, 'root')
    })
    expect(m.openFileIgnoringRules).not.toHaveBeenCalled()
  })
})
