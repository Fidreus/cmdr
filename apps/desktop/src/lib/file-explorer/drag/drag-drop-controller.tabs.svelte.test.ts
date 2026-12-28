/**
 * Dropping files onto a tab, and holding a drag over one, through the whole controller: the native
 * events in, the overlay and highlight while hovering, and the transfer dialog out. What each kind
 * of tab may take is pinned in `drop-destination.test.ts`; the timer's own rules in `tab-spring.test.ts`.
 *
 * `vi.mock` hoists per file, so this carries its own mock block, like its two sibling suites.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushSync } from 'svelte'
import { withConventions } from '#lib/platform/test-platform.js'
import type { VolumeInfo } from '../types'
import type { DropTarget } from './drop-target-hit-testing'
import {
  type AccessConfig,
  EXT_VOLUME,
  ROOT_VOLUME,
  SD_CARD_VOLUME,
  SAME_VOL_PATH_A,
  activeTabId,
  buildAccess,
  buildDialogs,
  buildTabs,
  folderTarget,
  paneTarget,
  selfDrag,
  tabAt,
  tabTarget,
} from './drag-drop-controller.test-fixtures'

interface DropEvent {
  type: 'enter' | 'over' | 'drop' | 'leave'
  paths?: string[]
  position?: { x: number; y: number }
  refused?: number
  rightButton?: boolean
}

const mocks = vi.hoisted(() => ({
  target: null as unknown,
  identity: null as unknown,
  isSelf: false,
  modifiers: { altHeld: false, cmdHeld: false, ctrlHeld: false, shiftHeld: false },
  isDialogOpen: false,
  volumes: [] as unknown[],
  onDrop: null as unknown,
  payloadKind: null as unknown,
  promise: {} as Record<string, (payload: unknown) => void>,
  updateOverlay: vi.fn(),
  hideOverlay: vi.fn(),
  trackEvent: vi.fn(() => Promise.resolve()),
  askDropChoice: vi.fn(),
  releasePromiseDrop: vi.fn(() => Promise.resolve()),
}))

vi.mock('#lib/tauri-commands/index.js', () => {
  const listener = (name: string) => (handler: (payload: unknown) => void) => {
    mocks.promise[name] = handler
    return Promise.resolve(() => {})
  }
  return {
    DEFAULT_VOLUME_ID: 'root',
    trackEvent: mocks.trackEvent,
    itemCountBucket: String,
    setSelfDragResolvedOperation: () => Promise.resolve(),
    statPathsKinds: () => Promise.resolve([]),
    storedSpellings: (_volumeId: string, paths: string[]) => Promise.resolve(paths),
    getHomeFolder: () => Promise.resolve('/Users/x'),
    resolvePathVolume: () => Promise.resolve({ volume: null, timedOut: false }),
    onAppPathDragDrop: (handler: unknown) => {
      mocks.onDrop = handler
      return Promise.resolve(() => {})
    },
    onDragImageSize: () => Promise.resolve(() => {}),
    onDragModifiers: () => Promise.resolve(() => {}),
    onDragPayloadKind: listener('kind'),
    onPromiseDropStarted: listener('started'),
    onPromiseDropReady: listener('ready'),
    onPromiseDropFailed: listener('failed'),
    releasePromiseDrop: mocks.releasePromiseDrop,
  }
})
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => mocks.volumes }))
vi.mock('#lib/ui/open-dialogs.svelte.js', () => ({ isAnySoftDialogOpen: () => mocks.isDialogOpen }))
vi.mock('#lib/ui/toast/index.js', () => ({ addToast: vi.fn(), dismissToast: vi.fn() }))
vi.mock('#lib/context-menu/window-context-menu.js', () => ({ askDropChoice: mocks.askDropChoice }))
vi.mock('../pane/file-operations/operation-start-gate', () => ({ operationStartIsBlocked: () => false }))
vi.mock('./drag-position', () => ({ toViewportPosition: (p: { x: number; y: number }) => p }))
vi.mock('./drop-target-hit-testing', () => ({ resolveDropTarget: () => mocks.target }))
vi.mock('./drag-drop', () => ({
  getIsDraggingFromSelf: () => mocks.isSelf,
  resetDraggingFromSelf: () => {
    mocks.isSelf = false
  },
  matchesSelfDragFingerprint: () => false,
  markAsSelfDrag: vi.fn(),
  storeSelfDragFingerprint: vi.fn(),
  clearSelfDragFingerprint: vi.fn(),
  getSelfDragFileInfos: () => null,
  getSelfDragIdentity: () => mocks.identity,
  clearSelfDragIdentity: () => {
    mocks.identity = null
  },
  endSelfDragSession: () => Promise.resolve(),
}))
vi.mock('./drag-overlay.svelte.js', () => ({
  showOverlay: vi.fn(),
  updateOverlay: mocks.updateOverlay,
  hideOverlay: mocks.hideOverlay,
}))
vi.mock('#lib/icon-cache.js', () => ({ getCachedIcon: () => undefined, getCachedCustomFolderIcon: () => undefined }))
vi.mock('../modifier-key-tracker.svelte', () => ({
  startModifierTracking: vi.fn(),
  stopModifierTracking: vi.fn(),
  getModifierState: () => mocks.modifiers,
  setModifiers: vi.fn(),
}))

import { createPendingPressKeys } from '../pane/file-operations/pending-press-keys'
import { createDragDropController } from './drag-drop-controller.svelte'
import { TAB_SPRING_DELAY_MS } from './tab-spring'

const AT = { x: 40, y: 12 }
const A_FOLDER = '/Users/x/source'
const B_FOLDER = '/Users/x/dest'
const DRAGGED = `${A_FOLDER}/a.txt`
const TAB_B = 'tab-b'

let dispose: (() => void) | undefined

/** Left pane: tab A (showing, where drags start) and tab B. Right pane: one tab. */
async function setup(config: AccessConfig = {}) {
  const full: AccessConfig = {
    paths: { left: A_FOLDER, right: '/Users/x/right' },
    volumes: [ROOT_VOLUME, EXT_VOLUME, SD_CARD_VOLUME],
    otherTabs: { left: [tabAt(TAB_B, { path: B_FOLDER })] },
    ...config,
  }
  mocks.volumes = full.volumes as VolumeInfo[]
  const tabs = buildTabs(full, (value) => {
    const live = $state(value)
    return live
  })
  const { dialogs, showTransfer, showAlert } = buildDialogs()
  let controller!: ReturnType<typeof createDragDropController>
  dispose = $effect.root(() => {
    controller = createDragDropController({
      access: {
        ...buildAccess(full),
        getPanePath: (pane) =>
          tabs.managers[pane].tabs.find((t) => t.id === tabs.managers[pane].activeTabId)?.path ?? '',
      },
      dialogs,
      pendingPressKeys: createPendingPressKeys(),
      getPaneWrapperEls: () => ({ left: undefined, right: undefined }),
      getTabMgr: tabs.getTabMgr,
      switchToTab: tabs.switchToTab,
    })
  })
  await controller.init()
  return { controller, showTransfer, showAlert, ...tabs }
}

function send(event: DropEvent): void {
  ;(mocks.onDrop as (event: DropEvent) => void)({ refused: 0, ...event })
  flushSync()
}

function hover(target: DropTarget | null): void {
  mocks.target = target
  send({ type: 'over', position: AT })
}

function startDragFrom(pane: 'left' | 'right', path: string, paths = [DRAGGED]): void {
  mocks.isSelf = true
  mocks.identity = selfDrag(pane, path, { sourcePaths: paths })
  mocks.target = paneTarget(pane)
  send({ type: 'enter', paths, position: AT })
}

function startExternalDrag(paths = ['/Users/x/Downloads/new.txt']): void {
  mocks.isSelf = false
  mocks.target = null
  send({ type: 'enter', paths, position: AT })
}

async function dropOn(target: DropTarget | null, paths = [DRAGGED], extra: Partial<DropEvent> = {}): Promise<void> {
  mocks.target = target
  send({ type: 'drop', paths, position: AT, ...extra })
  await settle()
}

async function settle(): Promise<void> {
  await vi.advanceTimersByTimeAsync(0)
}

/** The overlay's last answer. */
function overlay() {
  const [, , name, canDrop, operation] = mocks.updateOverlay.mock.lastCall as [number, number, string, boolean, string]
  return { name, canDrop, operation }
}

function dropOutcomes(): unknown[] {
  const calls = mocks.trackEvent.mock.calls as unknown as [string, { outcome: string }][]
  return calls.filter(([name]) => name === 'drop_received').map(([, props]) => props.outcome)
}

beforeEach(() => {
  withConventions('macos')
  vi.useFakeTimers()
  vi.clearAllMocks()
  Object.assign(mocks, { target: null, identity: null, isSelf: false, isDialogOpen: false, payloadKind: null })
  mocks.modifiers = { altHeld: false, cmdHeld: false, ctrlHeld: false, shiftHeld: false }
})

afterEach(() => {
  dispose?.()
  dispose = undefined
  vi.useRealTimers()
})

describe('files dropped onto an inactive tab', () => {
  it('go into its folder, and the tab stays in the background', async () => {
    const { showTransfer, switchToTab, managers } = await setup()
    startDragFrom('left', A_FOLDER)
    await dropOn(tabTarget(TAB_B))

    expect(showTransfer).toHaveBeenCalledTimes(1)
    expect(showTransfer.mock.calls[0][0]).toMatchObject({
      operationType: 'move',
      sourcePaths: [DRAGGED],
      destinationPath: B_FOLDER,
      destVolumeId: 'root',
      direction: 'left',
      sourcePaneSide: 'left',
    })
    expect(switchToTab).not.toHaveBeenCalled()
    expect(managers.left.activeTabId).toBe(activeTabId('left'))
  })

  it('use the tab’s volume, not the one its pane shows', async () => {
    const { showTransfer } = await setup({
      otherTabs: { right: [tabAt(TAB_B, { volumeId: 'ext', path: '/Volumes/Ext/backup' })] },
    })
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B, 'right'))
    expect(overlay()).toEqual({ name: 'backup', canDrop: true, operation: 'copy' })
    await dropOn(tabTarget(TAB_B, 'right'))
    expect(showTransfer.mock.calls[0][0]).toMatchObject({
      operationType: 'copy',
      destVolumeId: 'ext',
      destinationPath: '/Volumes/Ext/backup',
      direction: 'right',
    })
  })

  it('spell a tab at `~` out from the home folder, so a same-disk drop moves', async () => {
    const { showTransfer } = await setup({ otherTabs: { left: [tabAt(TAB_B, { path: '~/Documents' })] } })
    startDragFrom('left', A_FOLDER)
    await dropOn(tabTarget(TAB_B))
    expect(showTransfer.mock.calls[0][0]).toMatchObject({
      operationType: 'move',
      destinationPath: '/Users/x/Documents',
    })
  })

  it('are copied into a tab inside a zip, as the label says', async () => {
    const zipFolder = '/Users/x/backup.zip/docs'
    const { showTransfer } = await setup({ otherTabs: { left: [tabAt(TAB_B, { path: zipFolder })] } })
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    expect(overlay()).toEqual({ name: 'docs', canDrop: true, operation: 'copy' })
    await dropOn(tabTarget(TAB_B))
    expect(showTransfer.mock.calls[0][0]).toMatchObject({ operationType: 'copy', destinationPath: zipFolder })
  })

  it('come from another app too, and then no pane loses its selection', async () => {
    const { showTransfer } = await setup()
    startExternalDrag()
    await dropOn(tabTarget(TAB_B), ['/Users/x/Downloads/new.txt'])
    expect(showTransfer.mock.calls[0][0]).toMatchObject({
      sourcePaths: ['/Users/x/Downloads/new.txt'],
      destinationPath: B_FOLDER,
      sourcePaneSide: null,
    })
  })

  it('never go into the dragged folder itself, or inside it', async () => {
    const inside = `${A_FOLDER}/project/src`
    const { showTransfer } = await setup({ otherTabs: { left: [tabAt(TAB_B, { path: inside })] } })
    startDragFrom('left', A_FOLDER, [`${A_FOLDER}/project`])
    hover(tabTarget(TAB_B))
    expect(overlay().canDrop).toBe(false)
    await dropOn(tabTarget(TAB_B), [`${A_FOLDER}/project`])
    expect(showTransfer).not.toHaveBeenCalled()
    expect(dropOutcomes()).toEqual(['selfDescendant'])
  })

  it('ask Copy or Move after a right-button drag, and still go where they were dropped', async () => {
    withConventions('windows')
    let choose: (choice: string) => void = () => {}
    mocks.askDropChoice.mockReturnValue(new Promise((resolve) => (choose = resolve)))
    const { showTransfer, managers } = await setup()
    startDragFrom('left', A_FOLDER)
    await dropOn(tabTarget(TAB_B), [DRAGGED], { rightButton: true })
    // The tab moves on while the menu is up.
    managers.left.tabs[1].path = '/Users/x/elsewhere'
    choose('copy')
    await settle()
    expect(showTransfer.mock.calls[0][0]).toMatchObject({ operationType: 'copy', destinationPath: B_FOLDER })
  })

  it('that another app hands over later still go where they were dropped, though the tab moved on', async () => {
    const { showTransfer, managers } = await setup()
    mocks.promise.kind('promises')
    startExternalDrag([])
    hover(tabTarget(TAB_B))
    expect(overlay()).toMatchObject({ canDrop: true, operation: 'copy' })
    mocks.promise.started({ dropId: 'd1', itemCount: 1, source: { appName: 'Browser', pageUrl: null } })
    await dropOn(tabTarget(TAB_B), [])

    managers.left.tabs[1].path = '/Users/x/elsewhere'
    managers.left.tabs[1].volumeId = 'ext'
    mocks.promise.ready({ dropId: 'd1', paths: ['/drops/d1/cat.jpg'], failedCount: 0 })
    await settle()
    expect(showTransfer.mock.calls[0][0]).toMatchObject({
      destinationPath: B_FOLDER,
      destVolumeId: 'root',
      sourcePaneSide: null,
      promiseDropId: 'd1',
    })
  })
})

describe('a tab that can’t take files', () => {
  const readOnly = () => tabAt(TAB_B, { volumeId: SD_CARD_VOLUME.id, path: 'mtp://dev/65538/DCIM' })

  it('says so while hovering, and lights nothing up', async () => {
    const { controller } = await setup({ otherTabs: { left: [readOnly()] } })
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    expect(overlay().canDrop).toBe(false)
    expect(controller.getDropTargetPane()).toBeNull()
    expect(controller.getDropTargetTabId()).toBeNull()
  })

  it('takes no drop either: no dialog and no alert', async () => {
    const { showTransfer, showAlert } = await setup({ otherTabs: { left: [readOnly()] } })
    startDragFrom('left', A_FOLDER)
    await dropOn(tabTarget(TAB_B))
    expect(showTransfer).not.toHaveBeenCalled()
    expect(showAlert).not.toHaveBeenCalled()
    expect(dropOutcomes()).toEqual(['refusedTab'])
  })

  it('lets a promised file’s drop folder go', async () => {
    const { showTransfer } = await setup({ otherTabs: { left: [readOnly()] } })
    mocks.promise.kind('promises')
    startExternalDrag([])
    mocks.promise.started({ dropId: 'd1', itemCount: 1, source: { appName: null, pageUrl: null } })
    await dropOn(tabTarget(TAB_B), [])
    mocks.promise.ready({ dropId: 'd1', paths: ['/drops/d1/cat.jpg'], failedCount: 0 })
    await settle()
    expect(showTransfer).not.toHaveBeenCalled()
    expect(mocks.releasePromiseDrop).toHaveBeenCalledWith('d1')
  })
})

describe('the highlight', () => {
  it('is the tab’s own, never the whole pane’s, and moves with the drag', async () => {
    const { controller } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    expect(controller.getDropTargetTabId()).toBe(TAB_B)
    expect(controller.getDropTargetPane()).toBeNull()

    hover(paneTarget('right'))
    expect(controller.getDropTargetTabId()).toBeNull()
    expect(controller.getDropTargetPane()).toBe('right')
  })

  it.each(['drop', 'leave'] as const)('goes on %s', async (type) => {
    const { controller } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    send({ type, paths: [DRAGGED], position: AT })
    expect(controller.getDropTargetTabId()).toBeNull()
  })
})

describe('a drag held over a tab', () => {
  it('opens the tab, says so in the overlay, and leaves pane focus alone', async () => {
    const { controller, switchToTab } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS - 1)
    expect(switchToTab).not.toHaveBeenCalled()

    // From here the same spot is the active tab, so the hit test names the pane.
    mocks.target = paneTarget('left')
    await vi.advanceTimersByTimeAsync(1)
    expect(switchToTab.mock.calls).toEqual([['left', TAB_B, 'spring']])
    // Without another event from the OS: the hover was judged again.
    expect(controller.getDropTargetPane()).toBe('left')
    expect(overlay()).toEqual({ name: 'dest', canDrop: true, operation: 'move' })
  })

  it('works in the other pane too', async () => {
    const { switchToTab } = await setup({ otherTabs: { right: [tabAt(TAB_B)] } })
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B, 'right'))
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS)
    expect(switchToTab.mock.calls).toEqual([['right', TAB_B, 'spring']])
  })

  it.each([
    ['drops', () => dropOn(tabTarget(TAB_B))],
    [
      'leaves the window or is cancelled',
      () => {
        send({ type: 'leave' })
      },
    ],
    [
      'moves on to the list',
      () => {
        hover(paneTarget('left'))
      },
    ],
    [
      'moves off every target',
      () => {
        hover(null)
      },
    ],
  ])('opens nothing once the drag %s', async (_, end) => {
    const { switchToTab } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS - 1)
    end()
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS * 2)
    expect(switchToTab).not.toHaveBeenCalled()
  })

  it('opens nothing once the explorer is gone', async () => {
    const { controller, switchToTab } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    controller.cleanup()
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS)
    expect(switchToTab).not.toHaveBeenCalled()
  })

  it('opens nothing under a dialog, nor a tab that closed meanwhile', async () => {
    const { switchToTab, managers } = await setup()
    startDragFrom('left', A_FOLDER)
    mocks.isDialogOpen = true
    hover(tabTarget(TAB_B))
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS)
    mocks.isDialogOpen = false
    hover(null)
    hover(tabTarget(TAB_B))
    managers.left.tabs.splice(1, 1)
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS)
    expect(switchToTab).not.toHaveBeenCalled()
  })

  it('opens a read-only tab, which takes no drop itself', async () => {
    const phone = { ...SD_CARD_VOLUME, capabilities: {} } as unknown as VolumeInfo
    const { switchToTab } = await setup({
      volumes: [ROOT_VOLUME, phone],
      otherTabs: { left: [tabAt(TAB_B, { volumeId: phone.id, path: 'mtp://dev/65538/DCIM' })] },
    })
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    expect(overlay().canDrop).toBe(false)
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS)
    expect(switchToTab).toHaveBeenCalledOnce()
  })

  it('stays open when the drag is cancelled afterwards', async () => {
    const { managers } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS)
    send({ type: 'leave' })
    expect(managers.left.activeTabId).toBe(TAB_B)
  })

  it('judges no hover again once the drag ended while the tab opened', async () => {
    const { switchToTab } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    switchToTab.mockImplementation(() => {
      send({ type: 'leave' })
    })
    mocks.updateOverlay.mockClear()
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS)
    expect(mocks.updateOverlay).not.toHaveBeenCalled()
  })
})

describe('the label over a still cursor', () => {
  // Windows sends no `over` until the cursor moves, so the tabs' own changes have to redo the label.
  const TAB_C = tabAt('tab-c', { path: '/Users/x/third' })
  const threeTabs = { otherTabs: { left: [tabAt(TAB_B, { path: B_FOLDER }), TAB_C] } }

  it('follows a tab that goes to another folder, and the drop goes where it says', async () => {
    const { showTransfer, managers } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    managers.left.tabs[1].path = '/Volumes/Ext/elsewhere'
    managers.left.tabs[1].volumeId = 'ext'
    flushSync()
    expect(overlay()).toEqual({ name: 'elsewhere', canDrop: true, operation: 'copy' })
    await dropOn(tabTarget(TAB_B))
    expect(showTransfer.mock.calls[0][0]).toMatchObject({
      operationType: 'copy',
      destinationPath: '/Volumes/Ext/elsewhere',
      confirmDestination: false,
    })
  })

  it('says no as soon as the tab stops taking files', async () => {
    const { controller, managers } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    managers.left.tabs[1].unreachable = { originalPath: B_FOLDER, retrying: false } as never
    flushSync()
    expect(overlay().canDrop).toBe(false)
    expect(controller.getDropTargetTabId()).toBeNull()
  })

  it('names the tab that slid under it when one closed, which then waits its own time to open', async () => {
    const { managers, switchToTab } = await setup(threeTabs)
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS - 1)
    mocks.target = tabTarget('tab-c')
    managers.left.tabs.splice(1, 1)
    flushSync()
    expect(overlay().name).toBe('third')
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS - 1)
    expect(switchToTab).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(1)
    expect(switchToTab.mock.calls).toEqual([['left', 'tab-c', 'spring']])
  })

  it('stays gone when a tab changes after the drag ended', async () => {
    const { managers } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    send({ type: 'leave' })
    mocks.updateOverlay.mockClear()
    managers.left.tabs[1].path = '/Users/x/elsewhere'
    flushSync()
    expect(mocks.updateOverlay).not.toHaveBeenCalled()
  })
})

describe('a drop the label didn’t announce', () => {
  it.each([
    ['another folder', () => tabTarget(TAB_B), () => folderTarget(`${B_FOLDER}/inner`)],
    ['a target after none', () => null, () => tabTarget(TAB_B)],
  ])('asks, even with confirmations skipped: %s', async (_, named, landed) => {
    const { showTransfer } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(named())
    await dropOn(landed())
    expect(showTransfer.mock.calls[0][0].confirmDestination).toBe(true)
  })

  it('asks when it would move and the label said copy', async () => {
    const { showTransfer } = await setup()
    startDragFrom('left', A_FOLDER)
    mocks.modifiers = { ...mocks.modifiers, altHeld: true }
    hover(tabTarget(TAB_B))
    expect(overlay().operation).toBe('copy')
    mocks.modifiers = { ...mocks.modifiers, altHeld: false }
    await dropOn(tabTarget(TAB_B))
    expect(showTransfer.mock.calls[0][0]).toMatchObject({ operationType: 'move', confirmDestination: true })
  })

  it('needs no question when the label named it', async () => {
    const { showTransfer } = await setup()
    startDragFrom('left', A_FOLDER)
    hover(tabTarget(TAB_B))
    await dropOn(tabTarget(TAB_B))
    expect(showTransfer.mock.calls[0][0].confirmDestination).toBe(false)
  })
})

describe('where the drag started', () => {
  async function springTo(tabId: string) {
    hover(tabTarget(tabId))
    await vi.advanceTimersByTimeAsync(TAB_SPRING_DELAY_MS)
  }

  it('a drag that opened another tab transfers onto that tab’s background', async () => {
    const { showTransfer } = await setup()
    startDragFrom('left', A_FOLDER)
    await springTo(TAB_B)
    await dropOn(paneTarget('left'))
    expect(showTransfer.mock.calls[0][0]).toMatchObject({ sourcePaths: [DRAGGED], destinationPath: B_FOLDER })
    // The rows on screen are B's: nothing the drag took is selected there.
    expect(showTransfer.mock.calls[0][0].sourcePaneSide).toBeNull()
  })

  it('a drag that opened another tab and came back does nothing on the background', async () => {
    const { showTransfer, managers } = await setup()
    startDragFrom('left', A_FOLDER)
    await springTo(TAB_B)
    await springTo(activeTabId('left'))
    expect(managers.left.activeTabId).toBe(activeTabId('left'))
    hover(paneTarget('left'))
    expect(overlay().canDrop).toBe(false)
    await dropOn(paneTarget('left'))
    expect(showTransfer).not.toHaveBeenCalled()
    expect(dropOutcomes()).toEqual(['samePane'])
  })

  it('a drop onto the tab it started in does nothing while another tab shows', async () => {
    const { showTransfer } = await setup()
    startDragFrom('left', A_FOLDER)
    await springTo(TAB_B)
    hover(tabTarget(activeTabId('left')))
    expect(overlay().canDrop).toBe(false)
    await dropOn(tabTarget(activeTabId('left')))
    expect(showTransfer).not.toHaveBeenCalled()
  })

  it('a forced copy onto the tab it started in duplicates there', async () => {
    const { showTransfer } = await setup()
    mocks.modifiers = { ...mocks.modifiers, altHeld: true }
    startDragFrom('left', A_FOLDER)
    await springTo(TAB_B)
    await dropOn(tabTarget(activeTabId('left')))
    expect(showTransfer.mock.calls[0][0]).toMatchObject({ operationType: 'copy', destinationPath: A_FOLDER })
  })

  it('a folder in the opened tab takes the drop', async () => {
    const { showTransfer } = await setup()
    startDragFrom('left', A_FOLDER)
    await springTo(TAB_B)
    await dropOn(folderTarget(`${B_FOLDER}/inner`, 'left'))
    expect(showTransfer.mock.calls[0][0].destinationPath).toBe(`${B_FOLDER}/inner`)
  })

  it('a tab that moved to another folder mid-drag is a real destination', async () => {
    const { showTransfer, managers } = await setup()
    startDragFrom('left', A_FOLDER)
    managers.left.tabs[0].path = '/Users/x/moved-on'
    await dropOn(paneTarget('left'))
    expect(showTransfer.mock.calls[0][0].destinationPath).toBe('/Users/x/moved-on')
  })

  it('a tab that closed mid-drag still gives its files to the drop', async () => {
    const { showTransfer, managers } = await setup()
    startDragFrom('left', A_FOLDER)
    managers.left.tabs.splice(0, 1)
    managers.left.activeTabId = TAB_B
    await dropOn(paneTarget('left'))
    expect(showTransfer.mock.calls[0][0]).toMatchObject({
      sourcePaths: [DRAGGED],
      destinationPath: B_FOLDER,
      sourcePaneSide: null,
    })
  })

  it('a drag from search results is known by its tab, though no one volume holds its files', async () => {
    const { showTransfer } = await setup({
      paths: { left: 'search-results://s1', right: '/Users/x/right' },
      volumeIds: { left: 'search-results' },
    })
    mocks.isSelf = true
    mocks.identity = {
      ...selfDrag('left', 'search-results://s1'),
      sourceVolumeId: 'search-results',
    }
    await dropOn(paneTarget('left'), [SAME_VOL_PATH_A])
    expect(showTransfer).not.toHaveBeenCalled()
    expect(dropOutcomes()).toEqual(['samePane'])
  })
})
