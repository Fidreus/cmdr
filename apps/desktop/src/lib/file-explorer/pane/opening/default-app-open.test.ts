/**
 * Enter's default-app open: a row with no file another app can open is refused on
 * screen before any launch, the backend's own refusal (a direct SMB share whose macOS
 * mount is gone) gets the same toast, and macOS saying no is no longer silent.
 *
 * The capability check is the real one, over a list of one server, so the other
 * ids below classify off their shape alone (as `editor-open.test.ts` does).
 */
import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { OpenPathError } from '#lib/ipc/bindings.js'
import type { FileEntry } from '../../types'

const m = vi.hoisted(() => ({
  openFile: vi.fn<(path: string, volumeId: string | null) => Promise<void>>(),
  openFileIgnoringRules: vi.fn<(path: string, volumeId: string | null) => Promise<void>>(),
  defaultAppName: vi.fn<(path: string, options: { ignoreRules: boolean }) => Promise<string | null>>(),
  announceOpening: vi.fn<() => Promise<void>>(),
  addToast: vi.fn(),
  liveShortcuts: vi.fn<(commandId: string) => string[]>(),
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
  openFile: m.openFile,
  openFileIgnoringRules: m.openFileIgnoringRules,
  defaultAppName: m.defaultAppName,
  asOpenPathError: (error: unknown) => (error instanceof Refused ? error.failure : null),
}))
vi.mock('./opening-toast', () => ({ announceOpening: m.announceOpening, OPENING_TOAST_ID: 'opening-file' }))
vi.mock('#lib/ui/toast/index.js', () => ({ addToast: m.addToast }))
// The key and its params, so a test reads which message and what it named.
vi.mock(import('#lib/intl/messages.svelte.js'), async (importOriginal) => ({
  ...(await importOriginal()),
  tString: (key: string, params?: Record<string, unknown>) => `${key} ${JSON.stringify(params ?? {})}`,
}))
vi.mock(import('#lib/shortcuts/shortcuts-store.js'), async (importOriginal) => ({
  ...(await importOriginal()),
  getLiveShortcuts: m.liveShortcuts,
}))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({
  getVolumes: () => [{ id: 'sftp-testnas-22-me-1a2b', path: 'sftp://test_user_1@testnas.local:22/', fsType: 'sftp' }],
}))

import { explainCopyRefusal, openWithDefaultAppOrExplain } from './default-app-open'

const { openFile, openFileIgnoringRules, announceOpening, addToast } = m

function fileAt(path: string): FileEntry {
  return {
    name: path.slice(path.lastIndexOf('/') + 1),
    path,
    isDirectory: false,
    isSymlink: false,
    permissions: 0o644,
    owner: 'user',
    group: 'staff',
    iconId: 'file',
  }
}

/** The one toast raised, as `[text, options]`. */
function onlyToast(): [string, { id?: string; level?: string }] {
  expect(addToast).toHaveBeenCalledOnce()
  return addToast.mock.calls[0] as [string, { id?: string; level?: string }]
}

beforeEach(() => {
  vi.clearAllMocks()
  openFile.mockResolvedValue(undefined)
  openFileIgnoringRules.mockResolvedValue(undefined)
  announceOpening.mockResolvedValue(undefined)
  m.defaultAppName.mockResolvedValue('Music')
  m.liveShortcuts.mockImplementation((commandId) => (commandId === 'file.view' ? ['F3'] : []))
})

describe('a row with no file another app can open', () => {
  it('refuses a phone’s file with a toast pointing at the viewer, and launches nothing', async () => {
    await expect(openWithDefaultAppOrExplain('adb-r58m', fileAt('adb://R58M/sdcard/notes.txt'))).resolves.toBe(
      'refusedNotOnThisMac',
    )

    expect(openFile).not.toHaveBeenCalled()
    expect(announceOpening).not.toHaveBeenCalled()
    const [text, options] = onlyToast()
    expect(text).toContain('fileExplorer.open.notOnThisMac')
    expect(text).toContain('F3')
    expect(options.level).toBe('info')
  })

  it('names no key once the user removed every key from View', async () => {
    m.liveShortcuts.mockReturnValue([])

    await openWithDefaultAppOrExplain('adb-r58m', fileAt('adb://R58M/sdcard/notes.txt'))

    const [text] = onlyToast()
    expect(text).toBe('fileExplorer.open.notOnThisMacWithoutKey {}')
  })

  it('refuses a backup snapshot’s file, whose path looks like a plain one', async () => {
    await expect(
      openWithDefaultAppOrExplain('root', fileAt('/Users/test_user_10/repo/Browse snapshots/2026-10-01/notes.txt')),
    ).resolves.toBe('refusedNotOnThisMac')

    expect(openFile).not.toHaveBeenCalled()
  })
})

describe('a row that looks openable', () => {
  it('opens it on its own volume, announcing the launch', async () => {
    const entry = fileAt('/Users/test_user_10/notes.txt')

    await expect(openWithDefaultAppOrExplain('root', entry)).resolves.toBe('opened')

    expect(openFile).toHaveBeenCalledExactlyOnceWith('/Users/test_user_10/notes.txt', 'root')
    expect(announceOpening).toHaveBeenCalledExactlyOnceWith(entry, { ignoreRules: false })
    expect(addToast).not.toHaveBeenCalled()
  })

  // The reported bug: a direct SMB share whose macOS mount is gone lists
  // `/Volumes/…` rows nothing can open, and Enter on one did nothing at all.
  it('says why when the volume itself refuses, replacing the "Opening…" toast', async () => {
    openFile.mockRejectedValue(new Refused({ type: 'notOnThisMac' }))

    await expect(openWithDefaultAppOrExplain('smb-nas-public', fileAt('/Volumes/public/report.pdf'))).resolves.toBe(
      'refusedNotOnThisMac',
    )

    const [text, options] = onlyToast()
    expect(text).toContain('fileExplorer.open.notOnThisMac')
    expect(options.id).toBe('opening-file')
  })

  it('says the file didn’t open when macOS refuses it', async () => {
    openFile.mockRejectedValue(new Refused({ type: 'notOpened', exitCode: 1 }))

    await expect(openWithDefaultAppOrExplain('root', fileAt('/Users/test_user_10/report.pdf'))).resolves.toBe(
      'notOpened',
    )

    const [text, options] = onlyToast()
    expect(text).toContain('fileExplorer.open.didNotOpen')
    expect(text).toContain('report.pdf')
    expect(options).toMatchObject({ id: 'opening-file', level: 'warn' })
  })

  it('says why when Windows has no plain path other apps take for the file', async () => {
    openFile.mockRejectedValue(new Refused({ type: 'noPlainPath' }))

    await expect(openWithDefaultAppOrExplain('root', fileAt('/Users/test_user_10/report.pdf'))).resolves.toBe(
      'notOpened',
    )

    const [text, options] = onlyToast()
    expect(text).toContain('fileExplorer.open.noPlainPath')
    expect(text).toContain('report.pdf')
    expect(options).toMatchObject({ id: 'opening-file', level: 'warn' })
  })

  it('stays quiet when the person cancelled the launch themselves (a UAC prompt, the picker)', async () => {
    openFile.mockRejectedValue(new Refused({ type: 'cancelled' }))

    await expect(openWithDefaultAppOrExplain('root', fileAt('/Users/test_user_10/setup.exe'))).resolves.toBe(
      'notOpened',
    )

    expect(addToast).not.toHaveBeenCalled()
  })

  it('stays quiet when macOS didn’t answer in time, since the app may still open it', async () => {
    openFile.mockRejectedValue(new Refused({ type: 'timedOut' }))

    await expect(openWithDefaultAppOrExplain('root', fileAt('/Users/test_user_10/report.pdf'))).resolves.toBe(
      'notOpened',
    )

    expect(addToast).not.toHaveBeenCalled()
  })

  it('raises the reason only after the "Opening…" toast has landed, so the reason wins', async () => {
    let landOpeningToast = (): void => {}
    announceOpening.mockReturnValue(
      new Promise<void>((resolve) => {
        landOpeningToast = resolve
      }),
    )
    openFile.mockRejectedValue(new Refused({ type: 'notOpened', exitCode: 1 }))

    const opening = openWithDefaultAppOrExplain('root', fileAt('/Users/test_user_10/report.pdf'))
    await Promise.resolve()
    await Promise.resolve()
    expect(addToast).not.toHaveBeenCalled()

    landOpeningToast()
    await opening
    expect(addToast).toHaveBeenCalledOnce()
  })
})

describe('a file whose open-with rule names an app that’s gone', () => {
  const song = fileAt('/Users/test_user_10/Music/song.flac')

  beforeEach(() => {
    openFile.mockRejectedValue(new Refused({ type: 'ruleAppMissing', extension: 'flac', appName: 'foobar2000' }))
  })

  it('opens nothing else and says which rule and app, with a way on', async () => {
    await expect(openWithDefaultAppOrExplain('root', song)).resolves.toBe('notOpened')

    expect(openFileIgnoringRules).not.toHaveBeenCalled()
    expect(addToast).toHaveBeenCalledOnce()
    const [content, options] = addToast.mock.calls[0] as [unknown, Record<string, unknown>]
    expect(typeof content).not.toBe('string')
    expect(options).toMatchObject({ id: 'opening-file', level: 'warn', dismissal: 'persistent' })
    const props = options.props as { message: string; otherAppName: string | null }
    expect(props.message).toContain('fileExplorer.open.ruleAppMissing.message')
    expect(props.message).toContain('"fileName":"song.flac"')
    expect(props.message).toContain('"extension":"flac"')
    expect(props.message).toContain('"appName":"foobar2000"')
  })

  // "Open with default app" read like ⇧⏎'s "Open in default app", which follows the rules: the
  // button names the app it really opens, the one the OS picks.
  it('names the OS’s own app on the button, the app the open past the rules lands in', async () => {
    await openWithDefaultAppOrExplain('root', song)

    expect(m.defaultAppName).toHaveBeenCalledExactlyOnceWith('/Users/test_user_10/Music/song.flac', {
      ignoreRules: true,
    })
    const props = (addToast.mock.calls[0] as [unknown, { props: { otherAppName: string | null } }])[1].props
    expect(props.otherAppName).toBe('Music')
  })

  it('leaves the button nameless when the OS names no app for the type', async () => {
    m.defaultAppName.mockResolvedValue(null)
    await openWithDefaultAppOrExplain('root', song)

    const props = (addToast.mock.calls[0] as [unknown, { props: { otherAppName: string | null } }])[1].props
    expect(props.otherAppName).toBeNull()
  })

  it('the button opens the same file past the rules, naming the OS’s app', async () => {
    await openWithDefaultAppOrExplain('root', song)
    const props = (addToast.mock.calls[0] as [unknown, { props: { onOpenOtherwise: () => void } }])[1].props
    announceOpening.mockClear()

    props.onOpenOtherwise()
    await vi.waitFor(() => {
      expect(openFileIgnoringRules).toHaveBeenCalledExactlyOnceWith('/Users/test_user_10/Music/song.flac', 'root')
    })
    expect(announceOpening).toHaveBeenCalledExactlyOnceWith(song, { ignoreRules: true })
    expect(openFile).toHaveBeenCalledOnce()
  })

  it('still says why when the default app then refuses too', async () => {
    openFileIgnoringRules.mockRejectedValue(new Refused({ type: 'notOpened', exitCode: 1 }))

    await expect(openWithDefaultAppOrExplain('root', song, { ignoreRules: true })).resolves.toBe('notOpened')

    const [text] = onlyToast()
    expect(text).toContain('fileExplorer.open.didNotOpen')
  })
})

describe('a file on a server that opens by working copy', () => {
  const SITE = fileAt('sftp://test_user_1@testnas.local:22/srv/site.conf')
  const VOLUME = 'sftp-testnas-22-me-1a2b'

  it('goes to the backend with its volume, and leaves the words to what the download comes to', async () => {
    await expect(openWithDefaultAppOrExplain(VOLUME, SITE)).resolves.toBe('opened')

    expect(openFile).toHaveBeenCalledExactlyOnceWith(SITE.path, VOLUME)
    expect(announceOpening).not.toHaveBeenCalled()
    expect(addToast).not.toHaveBeenCalled()
  })

  it('offers the OS’s app, on the same server file, when a rule’s app is gone', async () => {
    const gone = new Refused({ type: 'ruleAppMissing', extension: 'conf', appName: 'Sublime Text' })
    await explainCopyRefusal(VOLUME, SITE, gone)

    const [, options] = addToast.mock.calls[0] as [unknown, { props: { onOpenOtherwise: () => void } }]
    options.props.onOpenOtherwise()
    await vi.waitFor(() => {
      expect(openFileIgnoringRules).toHaveBeenCalledExactlyOnceWith(SITE.path, VOLUME)
    })
  })
})
