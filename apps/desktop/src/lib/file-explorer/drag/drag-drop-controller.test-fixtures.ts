/**
 * Shared fixtures for the `drag-drop-controller.svelte.ts` characterization
 * suites, split across `drag-drop-controller.svelte.test.ts` (handler contracts)
 * and `drag-drop-controller.listeners.svelte.test.ts` (init / native listeners).
 *
 * Everything here is independent of the per-file `vi.mock` spies: the volume
 * constants, the `DragDropPayload` shape, and the `buildAccess` / `buildDialogs`
 * / `paneTarget` / `folderTarget` / `flushDrop` builders. Helpers that read the
 * hoisted module-mock spies (`lastOverlayArgs`, `dragDropHandler`,
 * `listenHandler`) stay duplicated in each test file — those spies are hoisted
 * per file and can't be shared through an import.
 */
import { vi, type Mock } from 'vitest'
import type { DropTarget } from './drop-target-hit-testing'
import type { PaneAccess } from '../pane/pane-access'
import type { FilePaneAPI } from '../pane/types'
import type { VolumeInfo } from '../types'
import type { createDialogState } from '../pane/dialogs/dialog-state.svelte'
import type { TransferDialogPropsData } from '../pane/file-operations/transfer-operations'
import type { TabManager } from '../tabs/tab-state-manager.svelte'
import type { TabState } from '../tabs/tab-types'
import type { SelfDragIdentity } from './drag-drop'
import type { createDragDropController } from './drag-drop-controller.svelte'
import type { DropTransferRequest } from './drop-transfer'

type DialogState = ReturnType<typeof createDialogState>
type ShowTransferSpy = ReturnType<typeof vi.fn<(props: TransferDialogPropsData) => void>>

/** Tauri drag-drop event payloads (a structural subset of the real shape). */
export type DragDropPayload =
  | { type: 'enter'; paths: string[]; position: { x: number; y: number } }
  | { type: 'over'; position: { x: number; y: number } }
  | { type: 'drop'; paths: string[]; position: { x: number; y: number } }
  | { type: 'leave' }

export const SAME_VOL_PATH_A = '/Users/x/a'
export const SAME_VOL_PATH_B = '/Users/x/b'
export const EXT_VOL_PATH = '/Volumes/Ext/dest'

export const ROOT_VOLUME: VolumeInfo = {
  id: 'root',
  name: 'Macintosh HD',
  path: '/',
  volumeType: 'local',
  mountIsReadOnly: false,
  supportsTrash: true,
} as unknown as VolumeInfo

export const EXT_VOLUME: VolumeInfo = {
  id: 'ext',
  name: 'Ext',
  path: '/Volumes/Ext',
  volumeType: 'local',
  mountIsReadOnly: false,
  supportsTrash: true,
} as unknown as VolumeInfo

// A read-only MTP SD card and a writable MTP device, both registered with
// `mtp://…` roots so `findVolumeIdForPath` resolves a dropped MTP-shaped path
// to them via longest-prefix.
export const SD_CARD_VOLUME: VolumeInfo = {
  id: 'mtp-dev:65538',
  name: 'Virtual Pixel 9 - SD Card',
  path: 'mtp://dev/65538',
  volumeType: 'mtp',
  mountIsReadOnly: true,
  supportsTrash: false,
} as unknown as VolumeInfo

export const MTP_VOLUME: VolumeInfo = {
  id: 'mtp-dev:65537',
  name: 'Virtual Pixel 9',
  path: 'mtp://dev/65537',
  volumeType: 'mtp',
  mountIsReadOnly: false,
  supportsTrash: false,
} as unknown as VolumeInfo

// A non-local share modeled with an `smb://…` root, standing in for the
// "registered backend-real volume that isn't the local disk" case.
//
// ⚠️ Not the shape a REAL connected SMB share has: that one is OS-mounted, so it
// reaches the FE from the `/Volumes` enumeration with `path: '/Volumes/share'`
// and absolute listing paths (see `./DETAILS.md` § "Self-drag identity").
// The tests here only need a registered non-local id, so the unrealistic root
// doesn't weaken them — but don't read this fixture as documentation of SMB.
export const SMB_VOLUME: VolumeInfo = {
  id: 'smb-server-share',
  name: 'share on server',
  path: 'smb://server/share',
  category: 'network',
  mountIsReadOnly: false,
  supportsTrash: false,
} as unknown as VolumeInfo

export interface AccessConfig {
  focusedPane?: 'left' | 'right'
  paths?: Partial<Record<'left' | 'right', string>>
  volumeIds?: Partial<Record<'left' | 'right', string>>
  volumes?: VolumeInfo[]
  paneRefs?: Partial<Record<'left' | 'right', Partial<FilePaneAPI>>>
  /** Inactive tabs per pane, beside its active one (`activeTabId(pane)`, made from `paths` and `volumeIds`). */
  otherTabs?: Partial<Record<'left' | 'right', TabState[]>>
}

/** The id of the tab each pane shows until a test switches it. */
export function activeTabId(pane: 'left' | 'right'): string {
  return `${pane}-active`
}

/** A tab as drops read one: where it is and whether it's reachable. */
export function tabAt(
  id: string,
  location: Partial<Pick<TabState, 'path' | 'volumeId' | 'unreachable'>> = {},
): TabState {
  return { id, volumeId: 'root', path: '/other/dir', unreachable: null, ...location } as TabState
}

/**
 * Both panes' tab managers, plus a `switchToTab` that really switches. `reactive` wraps them in
 * `$state`, which only a `.svelte.` file can do, for a test of what follows a tab's change.
 */
export function buildTabs(config: AccessConfig = {}, reactive: <T extends object>(value: T) => T = (value) => value) {
  const access = buildAccess(config)
  const manager = (pane: 'left' | 'right'): TabManager => {
    const active = tabAt(activeTabId(pane), { path: access.getPanePath(pane), volumeId: access.getPaneVolumeId(pane) })
    return { tabs: [active, ...(config.otherTabs?.[pane] ?? [])], activeTabId: active.id, closedStack: [] }
  }
  const managers = reactive({ left: manager('left'), right: manager('right') })
  const switchToTab = vi.fn((pane: 'left' | 'right', tabId: string) => {
    managers[pane].activeTabId = tabId
  })
  return { managers, getTabMgr: (pane: 'left' | 'right') => managers[pane], switchToTab }
}

/** A recorded self-drag from the tab `pane` shows, at `path`. */
export function selfDrag(
  pane: 'left' | 'right',
  path: string,
  overrides: Partial<SelfDragIdentity> = {},
): SelfDragIdentity {
  const origin = { paneId: pane, tabId: activeTabId(pane), path }
  return { sourceVolumeId: 'root', sourcePaths: [SAME_VOL_PATH_A], origin, startedAt: 1, ...overrides }
}

/** Drops `paths` straight into a pane (or a folder there), as the E2E door does. */
export function dropInto(
  controller: ReturnType<typeof createDragDropController>,
  paths: string[],
  pane: 'left' | 'right',
  folderPath?: string,
  rest: Partial<DropTransferRequest> = {},
): Promise<void> {
  return controller.handleFileDrop({
    paths,
    destination: controller.destinationIn(pane, folderPath),
    operation: 'copy',
    ...rest,
  })
}

export function buildAccess(config: AccessConfig = {}): PaneAccess {
  const otherPane = (pane: 'left' | 'right'): 'left' | 'right' => (pane === 'left' ? 'right' : 'left')
  return {
    getPaneRef: (pane) => config.paneRefs?.[pane] as FilePaneAPI | undefined,
    getPanePath: (pane) => config.paths?.[pane] ?? (pane === 'left' ? '/left/dir' : '/right/dir'),
    getPaneVolumeId: (pane) => config.volumeIds?.[pane] ?? 'root',
    getPaneHistory: () => ({ stack: [], currentIndex: 0 }),
    getFocusedPane: () => config.focusedPane ?? 'left',
    otherPane,
    getShowHiddenFiles: () => true,
    getVolumes: () => config.volumes ?? [ROOT_VOLUME],
    focusActivePane: vi.fn(),
  }
}

export function buildDialogs(): {
  dialogs: DialogState
  showTransfer: ShowTransferSpy
  showAlert: ReturnType<typeof vi.fn>
  mayCreateUnseen: Mock<() => Promise<boolean>>
} {
  const showTransfer = vi.fn<(props: TransferDialogPropsData) => void>()
  // `showAlert(title, message)` mirrors the real (unconverted) `DialogState.showAlert`
  // (`dialog-state.svelte.ts`): title and message are both `string` in production too,
  // and the real call site (`drag-drop-controller.svelte.ts`, untouched, out of scope
  // here) always passes them in this fixed order. An object payload here would
  // misrepresent the positional shape that code actually calls.
  // eslint-disable-next-line cmdr/no-confusable-callback-params -- fixed, well-known pair mirroring real showAlert(title, message), never reordered; see comment above
  const showAlert = vi.fn<(title: string, message: string) => void>()
  const mayCreateUnseen = vi.fn(() => Promise.resolve(false))
  const dialogs = { showTransfer, showAlert, mayCreateUnseen } as unknown as DialogState
  return { dialogs, showTransfer, showAlert, mayCreateUnseen }
}

/**
 * `handleDrop` fires `handleFileDrop` without awaiting; `handleFileDrop` awaits
 * the source volume, `statPathsKinds`, and `storedSpellings` before opening the
 * dialog. One macrotask turn drains every microtask those mocked calls queue, so
 * the dialog open lands before the assertion however many awaits the drop has.
 */
export async function flushDrop(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0))
}

export function paneTarget(paneId: 'left' | 'right'): DropTarget {
  return { type: 'pane', paneId }
}

export function tabTarget(tabId: string, paneId: 'left' | 'right' = 'left'): DropTarget {
  return { type: 'tab', tabId, paneId, element: document.createElement('button') }
}

export function folderTarget(path: string, paneId: 'left' | 'right' = 'left'): DropTarget {
  return {
    type: 'folder',
    path,
    paneId,
    element: { classList: { add: vi.fn(), remove: vi.fn() } } as unknown as HTMLElement,
  }
}
