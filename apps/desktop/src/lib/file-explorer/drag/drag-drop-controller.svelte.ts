import { tick, untrack } from 'svelte'
import {
  onDragImageSize,
  getHomeFolder,
  onDragModifiers,
  onAppPathDragDrop,
  resolvePathVolume,
  setSelfDragResolvedOperation,
  type PathVolumeResolution,
  type UnlistenFn,
} from '#lib/tauri-commands/index.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { toViewportPosition } from './drag-position'
import {
  getIsDraggingFromSelf,
  resetDraggingFromSelf,
  matchesSelfDragFingerprint,
  markAsSelfDrag,
  storeSelfDragFingerprint,
  clearSelfDragFingerprint,
  getSelfDragIdentity,
  clearSelfDragIdentity,
  endSelfDragSession,
  type DragOrigin,
  type SelfDragIdentity,
} from './drag-drop'
import { resolveDropTarget, type DropTarget } from './drop-target-hit-testing'
import {
  canTabSpringOpen,
  canonicalDropPath,
  dropDestinationOf,
  judgeDrop,
  type DropDestination,
  type DropDestinationContext,
  type DropVerdict,
} from './drop-destination'
import { createDropTransfer } from './drop-transfer'
import { letsNothingGo } from '../pane/file-operations/transfer-entry'
import { createTabSpring, type HoveredTab } from './tab-spring'
import { pathCrossesArchiveBoundary, pathInsideArchive } from '../pane/volume/archive-paths'
import { isForcedCopyDrag, pickDropOperation, type ModifierState } from './drop-operation'
import { reportDropReceived, type DropOutcome } from './drag-analytics'
import { askDropChoice } from '#lib/context-menu/window-context-menu.js'
import { convention } from '#lib/platform/index.js'
import { showOverlay, updateOverlay, hideOverlay, type OverlayFileInfo } from './drag-overlay.svelte.js'
import { getCachedCustomFolderIcon, getCachedIcon } from '#lib/icon-cache.js'
import {
  startModifierTracking,
  stopModifierTracking,
  getModifierState,
  setModifiers,
} from '../modifier-key-tracker.svelte'
import { addToast } from '#lib/ui/toast/index.js'
import { nextStepToast } from '#lib/ui/toast/next-step-toast.js'
import { isAnySoftDialogOpen } from '#lib/ui/open-dialogs.svelte.js'
import { createPromiseDropController, type ReceivedDrop } from './promise-drop-controller'
import { canAcceptDrag, emptyDropOutcome } from './promise-drop'
import type { PaneAccess } from '../pane/pane-access'
import type { PendingPressKeys } from '../pane/file-operations/pending-press-keys'
import type { createDialogState } from '../pane/dialogs/dialog-state.svelte'
import { getActiveTab, getAllTabs, type TabManager } from '../tabs/tab-state-manager.svelte'
import type { TabSwitchMethod } from '../tabs/tab-analytics'
import { tabLabelFor } from '../tabs/tab-label'
import type { TabId, TabState } from '../tabs/tab-types'
import type { DragAutoScrollFrameResult } from './drag-auto-scroll'
import { lastName } from '#lib/path/grammar.js'
import { shownName } from '#lib/path/escape.js'

type DialogState = ReturnType<typeof createDialogState>

/** What a drag carries, as the hover and the drop both read it. */
interface DragSource {
  /** A self-drag's recorded source, when it can be dispatched against ({@link consumableSelfDragIdentity}). */
  identity: SelfDragIdentity | undefined
  /** The dragged paths, as their own volume knows them. */
  paths: string[]
  /** The tab a self-drag started in; `null` for another app's drag. */
  origin: DragOrigin | null
}

export interface DragDropControllerDeps {
  access: PaneAccess
  dialogs: DialogState
  /** Holds what the person presses between a drop and its dialog, as for F5. */
  pendingPressKeys: PendingPressKeys
  /** Live reference to the pane-wrapper element record, used for hit-testing. */
  getPaneWrapperEls: () => Record<'left' | 'right', HTMLDivElement | undefined>
  getTabMgr: (pane: 'left' | 'right') => TabManager
  /** Opens a tab in its pane, leaving the pane focus where it is. For the one a drag is held over. */
  switchToTab: (pane: 'left' | 'right', tabId: TabId, method: TabSwitchMethod) => void
  /**
   * Resolves a path to its containing volume (backend `resolve_path_volume`),
   * the fallback when a dropped path matches no registered volume root. Injected
   * so the controller stays headless-testable; defaults to the real command.
   */
  resolvePathVolume?: (path: string) => Promise<PathVolumeResolution>
  /** The user's home folder, for a `~` pane path; injected for the same reason. Defaults to the backend's app-path spelling (`getHomeFolder`). */
  homeDir?: () => Promise<string>
}

/** What a drop does, as its label says it: where the files go, and whether they move. */
interface DropPromise {
  /** `null`: "Can't drop here". */
  destination: DropDestination | null
  operation: 'move' | 'copy'
}

/** What each refusal reports. A drop that lands nowhere is counted by why. */
const REFUSAL_OUTCOMES: Record<Exclude<DropVerdict['kind'], 'accepted'>, DropOutcome> = {
  noTarget: 'noTarget',
  sameTab: 'samePane',
  refusedTab: 'refusedTab',
  selfDescendant: 'selfDescendant',
}

/**
 * Owns the native drag-and-drop band lifted out of `DualPaneExplorer`: the
 * drop-target highlight state, the drag handlers, the three Tauri drag
 * listeners (`onDragDropEvent`, `drag-image-size`, `drag-modifiers`), and the
 * folder-highlight `$effect`. What a target takes is `drop-destination.ts`,
 * opening the dialog is `drop-transfer.ts`, and holding over a tab is `tab-spring.ts`.
 *
 * The `$effect` is created synchronously in this factory body (the
 * `initListingDiffSync` pattern, landmine L3) so it lands in the component's
 * effect-tracking context; it must NOT be moved into `init()` or `onMount`.
 * `init()` registers the three async listeners and is called from the
 * component's `onMount`; `cleanup()` unsubscribes them and stops modifier
 * tracking, called from `onDestroy`.
 *
 * The self-drag fingerprint dance, the leave-vs-drop cleanup asymmetry, the
 * `pushSelfDragOpIfChanged` dedupe, and the `externalDragHasLargeImage`
 * suppression all moved verbatim — they encode hard-won native-drag behavior.
 */
export function createDragDropController(deps: DragDropControllerDeps) {
  const { access, dialogs, pendingPressKeys, getPaneWrapperEls, getTabMgr } = deps
  const { handleFileDrop } = createDropTransfer({
    dialogs,
    pendingPressKeys,
    getVolumes: access.getVolumes,
    resolvePathVolume: deps.resolvePathVolume ?? resolvePathVolume,
  })

  // For a pane or tab at `~` (`canonicalDropPath`). Empty until it lands.
  let home = ''
  ;(deps.homeDir ?? getHomeFolder)()
    .then((dir) => {
      // eslint-disable-next-line cmdr/no-raw-path-arithmetic -- the home folder is never a volume root, so its trailing slash can go
      home = dir.endsWith('/') ? dir.slice(0, -1) : dir
    })
    .catch(() => undefined)

  // Drag image size from the source app (macOS only, via swizzle).
  // If the source provides a large preview (like Finder), we suppress our overlay.
  const smallDragImageThreshold = 32
  let externalDragHasLargeImage = false

  // Drop target highlight state: which pane (if any) is the active drop target
  let dropTargetPane = $state<'left' | 'right' | null>(null)

  // The directory row or the inactive tab under the drag, when a drop there would land
  let dropTargetFolderEl = $state<HTMLElement | null>(null)
  let dropTargetTabId = $state<TabId | null>(null)

  // Paths being dragged for the current drag session. Captured on drag-enter,
  // cleared on drag-leave/drop. Used to block dropping onto the source itself
  // or into one of its descendants.
  let currentDragSourcePaths: string[] = []

  // Last cursor position seen during the current drag. Used to re-run handleDragOver
  // when the modifier state changes without a mouse move (so the OS "+" badge can
  // update via setSelfDragResolvedOperation even when the cursor is still), and
  // after auto-scroll reveals a different row under a stationary cursor.
  let lastDragPosition: { x: number; y: number } | null = null

  // What the drag's label last said, so a drop can tell when it does something else (`isOffLabel`).
  let lastPromise: DropPromise | null = null

  // Last resolved op pushed to the native side. Dedupe for IPC traffic.
  let lastPushedSelfDragOp: 'move' | 'copy' | 'none' | null = null

  let dragAutoScrollPane: 'left' | 'right' | null = null
  let dragAutoScrollPosition: { x: number; y: number } | null = null
  let dragAutoScrollFrame: number | null = null
  let lastAutoScrollTimestamp: number | null = null

  let unlistenDragDrop: UnlistenFn | undefined
  let unlistenDragImageSize: UnlistenFn | undefined
  let unlistenDragModifiers: UnlistenFn | undefined

  // Drops from other apps that hand over promises, not files (a browser image).
  // Their files arrive after wry's drop, then take the normal Copy path below.
  const promiseDrops = createPromiseDropController({
    openTransfer: (drop: ReceivedDrop) => {
      void handleFileDrop({
        paths: drop.paths,
        destination: drop.destination,
        operation: 'copy',
        sourcePaneSide: null,
        promised: { dropId: drop.dropId, sourceDisplay: drop.sourceDisplay },
      })
    },
  })

  const tabSpring = createTabSpring((tab) => void springOpen(tab))

  const inactiveAutoScrollResult: DragAutoScrollFrameResult = { active: false, scrolled: false }

  function destinationContext(): DropDestinationContext {
    return { getTabMgr, home }
  }

  /** The destination a caller names by pane (the E2E `triggerFileDrop`): a folder there, else the pane's own. */
  function destinationIn(paneId: 'left' | 'right', folderPath?: string): DropDestination {
    const { volumeId, path } = getActiveTab(getTabMgr(paneId))
    return { pane: paneId, volumeId, path: folderPath ?? canonicalDropPath(path, home) }
  }

  /** The open tab `tabId` names, or `undefined` once it's gone. */
  function findTab({ paneId, tabId }: HoveredTab): TabState | undefined {
    return getAllTabs(getTabMgr(paneId)).find((tab) => tab.id === tabId)
  }

  /**
   * Opens the tab a drag was held over (`tab-spring.ts`), then judges the hover again: the tab under
   * the cursor is now its pane's own. ❗ The switch unmounts the pane showing before, which may be
   * the one the drag started from: DETAILS § "Holding a drag over a tab opens it".
   */
  async function springOpen(hovered: HoveredTab): Promise<void> {
    const tab = findTab(hovered)
    if (!tab || isAnySoftDialogOpen() || !canAcceptDrag(promiseDrops.payloadKind())) return
    if (!canTabSpringOpen(tab, access.getVolumes())) return
    deps.switchToTab(hovered.paneId, hovered.tabId, 'spring')
    await tick()
    if (lastDragPosition !== null) handleDragOver(lastDragPosition)
  }

  /** Extracts the last path component as a display name. */
  function extractFolderName(path: string): string {
    return lastName(path) || path
  }

  /**
   * Builds overlay file infos from drag paths. For a drag of ours, a row's kind and icon come from
   * what the pane recorded at drag start; the names are always the dragged paths' own.
   */
  function buildOverlayFileInfos(paths: string[]): OverlayFileInfo[] {
    const ownInfos = getIsDraggingFromSelf() ? (getSelfDragIdentity()?.fileInfos ?? []) : []

    return paths.slice(0, 20).map((p) => {
      const name = p.split('/').pop() || p
      const own = ownInfos.find((info) => info.path === p)
      if (own) {
        const customIcon = own.isDirectory ? getCachedCustomFolderIcon(p) : undefined
        return {
          name: shownName(name),
          iconUrl: customIcon ?? getCachedIcon(own.iconId),
          isDirectory: own.isDirectory,
        }
      }
      // Another app's file, or a row the pane hadn't loaded: the name is all there is.
      const ext = name.includes('.') ? name.split('.').pop() || '' : ''
      const iconUrl = ext ? getCachedIcon(`ext:${ext}`) : undefined
      return { name, iconUrl, isDirectory: false }
    })
  }

  /** Resolves the target display name for the overlay action line. */
  function resolveTargetDisplayName(target: DropTarget | null): string | null {
    if (!target) return null
    if (target.type === 'folder') return extractFolderName(target.path)
    if (target.type === 'pane') return extractFolderName(access.getPanePath(target.paneId))
    const tab = findTab(target)
    if (!tab) return null
    return tabLabelFor(
      tab,
      access.getVolumes().find((v) => v.id === tab.volumeId),
    )
  }

  /** Called on drag enter to initialize the overlay with file infos. */
  function handleDragEnter(paths: string[], position: { x: number; y: number }) {
    // Skip the overlay when an external drag has a large source image (like Finder's preview).
    // Self-drags always show the overlay (the OS drag image is transparent inside the window).
    const suppressOverlay = externalDragHasLargeImage && !getIsDraggingFromSelf()
    if (!suppressOverlay) {
      const overlayInfos = buildOverlayFileInfos(paths)
      showOverlay(overlayInfos, paths.length)
    }
    startModifierTracking()
    handleDragOver(position)
  }

  /** The path a drop on `target` writes into (`dropDestinationOf`), for the operation rules. */
  function targetPathOf(target: DropTarget | null): string | null {
    return target && (dropDestinationOf(target, destinationContext())?.path ?? null)
  }

  function scheduleDragAutoScroll() {
    if (dragAutoScrollFrame !== null) return
    if (typeof requestAnimationFrame !== 'function') return
    dragAutoScrollFrame = requestAnimationFrame(runDragAutoScrollFrame)
  }

  function stopDragAutoScroll() {
    if (dragAutoScrollFrame !== null && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(dragAutoScrollFrame)
    }
    dragAutoScrollPane = null
    dragAutoScrollPosition = null
    dragAutoScrollFrame = null
    lastAutoScrollTimestamp = null
  }

  function updateDragAutoScrollTarget(paneId: 'left' | 'right' | null, position: { x: number; y: number }) {
    if (!paneId) {
      stopDragAutoScroll()
      return
    }
    if (dragAutoScrollPane !== paneId) {
      lastAutoScrollTimestamp = null
    }
    dragAutoScrollPane = paneId
    dragAutoScrollPosition = position
    scheduleDragAutoScroll()
  }

  function runDragAutoScrollFrame(timestamp: number) {
    dragAutoScrollFrame = null
    const paneId = dragAutoScrollPane
    const position = dragAutoScrollPosition
    if (!paneId || !position) {
      stopDragAutoScroll()
      return
    }

    const elapsedMs =
      lastAutoScrollTimestamp === null ? 16.67 : Math.min(50, Math.max(0, timestamp - lastAutoScrollTimestamp))
    lastAutoScrollTimestamp = timestamp

    const result = access.getPaneRef(paneId)?.autoScrollDuringDrag(position, elapsedMs) ?? inactiveAutoScrollResult
    if (result.scrolled && lastDragPosition) {
      handleDragOver(lastDragPosition, { updateAutoScroll: false })
    }
    if (result.active) {
      scheduleDragAutoScroll()
    } else {
      stopDragAutoScroll()
    }
  }

  /**
   * Whose selection a self-drag's transfer works on: the pane it started in, while that pane still
   * shows the tab. `null` for another app's drag, or once a sprung tab took the pane over, where
   * the rows on screen are nothing the drag took.
   */
  function sourcePaneOf(origin: DragOrigin | null): 'left' | 'right' | null {
    if (!origin) return null
    return getActiveTab(getTabMgr(origin.paneId)).id === origin.tabId ? origin.paneId : null
  }

  /**
   * What the drag carries. Tied to the existing self-drag flag, NOT a parallel detection: a genuine
   * external drag has no in-flight self-drag, so its (real, local) `paths` stand.
   */
  function readDragSource(paths: string[]): DragSource {
    if (!getIsDraggingFromSelf()) return { identity: undefined, paths, origin: null }
    const identity = consumableSelfDragIdentity()
    // Where it started holds whichever volume its rows live on.
    return { identity, paths: identity?.sourcePaths ?? paths, origin: getSelfDragIdentity()?.origin ?? null }
  }

  /** The hover's and the drop's shared verdict (`drop-destination.ts`). */
  function judge(target: DropTarget | null, source: DragSource, modifiers: ModifierState): DropVerdict {
    return judgeDrop({
      ...destinationContext(),
      target,
      sourcePaths: source.paths,
      origin: source.origin,
      isForcedCopy: isForcedCopyDrag(modifiers),
      volumes: access.getVolumes(),
    })
  }

  function nothingLeaves(source: DragSource): boolean {
    return letsNothingGo({ volumeId: source.identity?.sourceVolumeId, paths: source.paths }, access.getVolumes())
  }

  /** The operation a drop on `target` runs, for the overlay's label and the drop alike. */
  function operationFor(
    target: DropTarget | null,
    source: DragSource,
    paths: string[],
    modifiers: ModifierState,
  ): 'move' | 'copy' {
    const targetPath = targetPathOf(target)
    return pickDropOperation({
      sourcePath: operationSourcePath(source.identity, paths),
      sourceLetsNothingGo: nothingLeaves(source),
      // Judged by the recorded paths of a self-drag: a pasteboard path of an archive entry names no archive.
      sourceInsideArchive: source.paths.some(pathInsideArchive),
      targetPath,
      // Onto the archive's own row or anywhere inside it: a drop onto `backup.zip` adds to it.
      targetInsideArchive: targetPath !== null && pathCrossesArchiveBoundary(targetPath),
      volumes: access.getVolumes(),
      modifiers,
    })
  }

  function hitTest(position: { x: number; y: number }): DropTarget | null {
    const { left, right } = getPaneWrapperEls()
    return resolveDropTarget(position.x, position.y, left, right)
  }

  /** Lights up `target`: the pane as a whole, or the one row or tab. `null` lights up nothing. */
  function highlight(target: DropTarget | null) {
    dropTargetPane = target?.type === 'pane' ? target.paneId : null
    // Set once per change, so a drag resting on a row doesn't toggle its class on every event.
    dropTargetFolderEl = target?.type === 'folder' ? target.element : null
    dropTargetTabId = target?.type === 'tab' ? target.tabId : null
  }

  /** Updates drop-target highlights and overlay as the cursor moves during a drag. */
  function handleDragOver(position: { x: number; y: number }, options: { updateAutoScroll?: boolean } = {}) {
    lastDragPosition = position
    const target = hitTest(position)
    const hoveredTab = target?.type === 'tab' ? target : null
    if (options.updateAutoScroll !== false) {
      // Over a tab there's no list to scroll: the rows under it are another tab's.
      updateDragAutoScrollTarget(hoveredTab ? null : (target?.paneId ?? null), position)
    }
    tabSpring.hover(hoveredTab && { paneId: hoveredTab.paneId, tabId: hoveredTab.tabId })

    // One modifier read for the highlight, the overlay, and the resolved op, so
    // the highlight can only promise what `handleDrop` will actually do.
    const modifiers = getModifierState()
    const source = readDragSource(currentDragSourcePaths)
    // A drag carrying nothing droppable (plain text, a bare link) lights nothing
    // up: same treatment as a drop onto its own source.
    const verdict = judge(target, source, modifiers)
    const canDrop = canAcceptDrag(promiseDrops.payloadKind()) && verdict.kind === 'accepted'
    highlight(canDrop ? target : null)

    const operation = operationFor(target, source, currentDragSourcePaths, modifiers)
    updateOverlay(position.x, position.y, resolveTargetDisplayName(target), canDrop, operation)
    lastPromise = { destination: canDrop ? verdict.destination : null, operation }

    pushSelfDragOpIfChanged(canDrop ? operation : 'none')
  }

  /** Reads all of what a target's verdict and label rest on, so the effect calling it runs when any changes. */
  function followTargets(): unknown[] {
    const managers = [getTabMgr('left'), getTabMgr('right')]
    const tabs = managers.flatMap((mgr) => mgr.tabs.map((tab) => [tab.id, tab.volumeId, tab.path, tab.unreachable]))
    return [access.getVolumes(), managers.map((mgr) => mgr.activeTabId), tabs]
  }

  /**
   * Whether a drop does something other than the drag's label last said. The drop judges afresh, and
   * rows can land or shift under a still cursor, which sends no `over` on Windows. It still runs, but
   * never without its dialog.
   */
  function isOffLabel({ destination, operation }: { destination: DropDestination; operation: 'move' | 'copy' }) {
    if (lastPromise === null) return false
    const named = lastPromise.destination
    const isSameFolder = named?.volumeId === destination.volumeId && named.path === destination.path
    return !isSameFolder || lastPromise.operation !== operation
  }

  /**
   * Pushes the resolved op to the native side so the OS-drawn feedback tracks reality: on macOS
   * the "+" copy badge of a self-drag (Copy → +, Move → no badge; `none` is ignored there), on
   * Windows the drop target's cursor for every drag (Copy, Move, or the no-drop cursor). Deduped
   * via `lastPushedSelfDragOp` to keep IPC traffic to op transitions only.
   */
  function pushSelfDragOpIfChanged(operation: 'move' | 'copy' | 'none') {
    if (operation === lastPushedSelfDragOp) return
    lastPushedSelfDragOp = operation
    void setSelfDragResolvedOperation(operation)
  }

  /**
   * Handles the drop event: resolves the target and opens the transfer dialog. `rightButton`: the
   * right mouse button carried it, so it asks Copy or Move first where the platform does.
   */
  function handleDrop(paths: string[], position: { x: number; y: number }, rightButton = false) {
    const target = hitTest(position)
    // For our own in-flight drag, the source identity comes from app state — the
    // volume the user dragged FROM and the paths as that volume knows them — not
    // the lossy pasteboard round-trip.
    const source = readDragSource(paths)

    // Read modifiers BEFORE stopping the tracker (which resets state).
    // Same source-of-truth as the overlay (`handleDragOver`) so the displayed
    // operation, and the verdict, match what we actually run.
    const modifiers = getModifierState()
    const operation = operationFor(target, source, paths, modifiers)
    const verdict = judge(target, source, modifiers)
    const offLabel = verdict.kind === 'accepted' && isOffLabel({ destination: verdict.destination, operation })

    endHover()

    // Every arm below reports, refusals included. A drop that lands nowhere feels
    // identical to one that works, so a transfer-only count would show a smoothly
    // working feature while people keep missing the target. `origin` is what makes
    // drag readable as an INPUT PATH: `file_transfer_completed` can't say how an
    // operation was started, because by the time it settles nothing remembers.
    const origin = source.identity ? 'self' : 'external'
    const report = (outcome: DropOutcome) => {
      reportDropReceived(origin, outcome, operation, paths.length)
    }

    // An external drop with no paths: file promises (a browser image), whose files
    // arrive later, or nothing usable at all. Never a `transfer` here.
    if (paths.length === 0 && !source.identity) {
      handleEmptyExternalDrop(verdict, report)
      return
    }
    if (verdict.kind !== 'accepted') {
      report(REFUSAL_OUTCOMES[verdict.kind])
      return
    }

    // Captured here, all of it: the drop menu below may stay up while a tab moves on.
    const { destination } = verdict
    const sourcePaneSide = sourcePaneOf(source.origin)
    const transfer = (op: 'move' | 'copy', isOffLabel = offLabel) => {
      reportDropReceived(origin, 'transfer', op, paths.length)
      const { identity } = source
      void handleFileDrop({ paths, destination, operation: op, identity, sourcePaneSide, isOffLabel })
    }
    // A right-button drop asks first where the platform does (Explorer's Copy here, Move here,
    // Cancel), offering the keys' and volumes' answer first. The identity is consumed above, so
    // the resets the drop runs meanwhile can't take it.
    if (rightButton && convention('rightDrag') === 'asksOnDrop') {
      void askDropChoice(position, operation).then((choice) => {
        if (choice === null) report('cancelled')
        else if (choice === 'noMenu') transfer(operation)
        // The menu offers Move whatever the items' place. ❗ The dialog then says why it's a copy, so it
        // shows also with "Skip confirmation" on: else the picked Move would copy unseen.
        else if (choice === 'move' && nothingLeaves(source)) transfer('copy', true)
        else transfer(choice)
      })
      return
    }
    transfer(operation)
  }

  /** An external drop holding a path no app path names (#1311): left whole and the person told,
   * ❌ never a transfer of the rest, which would quietly copy fewer items than were dragged. */
  function refuseUncrossedDrop(itemCount: number) {
    endHover()
    reportDropReceived('external', 'nothingUsable', 'copy', itemCount)
    addToast(tString('fileExplorer.drop.uncrossedPaths'), { level: 'warn', ...nextStepToast('drop-refused') })
  }

  /**
   * An external drop that carried no paths. A promise drop (a browser image) hands
   * its destination to `promiseDrops`, which opens the Copy dialog once the files land
   * (or lets them go when nothing takes them); anything else had nothing usable.
   */
  function handleEmptyExternalDrop(verdict: DropVerdict, report: (outcome: DropOutcome) => void) {
    const outcome = emptyDropOutcome(promiseDrops.payloadKind())
    report(verdict.kind === 'accepted' ? outcome : REFUSAL_OUTCOMES[verdict.kind])
    if (outcome !== 'promise') return
    promiseDrops.dropped(verdict.kind === 'accepted' ? verdict.destination : null)
  }

  /**
   * The source path fed to `pickDropOperation` (move-vs-copy). For a recorded
   * self-drag the pasteboard path may be volume-relative (MTP), which can't be
   * matched to a volume root, so we use the recorded source volume's ROOT path
   * instead — that's what makes a same-volume MTP move resolve to Move, not
   * Copy. Otherwise the first dropped path.
   */
  function operationSourcePath(recordedIdentity: SelfDragIdentity | undefined, paths: string[]): string | null {
    const firstPath = paths.at(0) ?? null
    if (recordedIdentity) {
      return access.getVolumes().find((v) => v.id === recordedIdentity.sourceVolumeId)?.path ?? firstPath
    }
    return firstPath
  }

  /**
   * The recorded self-drag identity to consume, or undefined when there's none
   * to trust. We trust it only when its `sourceVolumeId` is a REGISTERED
   * backend-real volume: that's what makes the MTP self-drag correct (a real
   * volume + volume-relative paths). A search-results pane records the volume its
   * rows live on (`SearchSnapshot.volumeId`), so its drag is trusted the same way
   * while that volume is registered, and falls through to the resolver once it
   * isn't (a phone unplugged under an open results pane). A registry-membership
   * check, not a string compare.
   */
  function consumableSelfDragIdentity(): SelfDragIdentity | undefined {
    const identity = getSelfDragIdentity()
    if (!identity) return undefined
    const isRegisteredVolume = access.getVolumes().some((v) => v.id === identity.sourceVolumeId)
    return isRegisteredVolume ? identity : undefined
  }

  /** Clears all drop target highlight state. */
  function clearDropTargets() {
    highlight(null)
  }

  /** Ends everything a drag over the window shows or has pending: it dropped, or it left. */
  function endHover() {
    clearDropTargets()
    lastPromise = null
    tabSpring.cancel()
    stopDragAutoScroll()
    hideOverlay()
    stopModifierTracking()
  }

  // Manage folder drop-target highlight class imperatively (element lives in child component).
  // Created synchronously in the factory body (L3) so it lands in the component's
  // effect-tracking context — NOT in init() / onMount.
  $effect(() => {
    const el = dropTargetFolderEl
    if (el) {
      el.classList.add('folder-drop-target')
      return () => {
        el.classList.remove('folder-drop-target')
      }
    }
  })

  // A tab can close, move, or go elsewhere under a still cursor, and a drive can leave, while Windows
  // sends no `over` until the cursor moves. So their changes judge the hover again, once the bar
  // shows them: the label, the highlight, and the spring always speak of the tab that's there now.
  $effect(() => {
    followTargets()
    untrack(() => {
      if (lastDragPosition !== null) handleDragOver(lastDragPosition)
    })
  })

  /** Registers the three native-drag Tauri listeners. Called from the component's `onMount`. */
  async function init(): Promise<void> {
    await promiseDrops.init()

    // Listen for drag image size from native swizzle (macOS).
    // Fires before the Tauri drag enter event, so the flag is ready when handleDragEnter runs.
    unlistenDragImageSize = await onDragImageSize((payload) => {
      const { width, height } = payload
      externalDragHasLargeImage = width > smallDragImageThreshold || height > smallDragImageThreshold
    })

    // Listen for native modifier key state during drags (macOS).
    // [NSEvent modifierFlags] works even when the webview doesn't have keyboard focus.
    unlistenDragModifiers = await onDragModifiers((payload) => {
      setModifiers(payload)
      // Re-evaluate the resolved op (and overlay action line) on modifier change
      // without a mouse move. Otherwise the OS "+" badge wouldn't update until
      // the cursor moves, lagging the user's intent.
      if (lastDragPosition !== null) {
        handleDragOver(lastDragPosition)
      }
    })

    // Register drag-and-drop target handler for external and pane-to-pane drops.
    // Its `paths` arrive as app paths: the OS's native `C:\…` crosses at the door (#1311).
    unlistenDragDrop = await onAppPathDragDrop((event) => {
      const { type } = event
      if (type === 'enter') {
        const paths = event.paths
        // Re-entry detection: if not currently flagged as self-drag but
        // fingerprint matches, restore the flag before any highlight logic
        if (!getIsDraggingFromSelf() && matchesSelfDragFingerprint(paths)) {
          markAsSelfDrag()
        }
        // On first entry of a self-drag, store fingerprint for re-entry detection
        if (getIsDraggingFromSelf() && !matchesSelfDragFingerprint(paths)) {
          storeSelfDragFingerprint(paths)
        }
        // Every enter pushes its first op afresh: the last drag's may not hold natively.
        lastPushedSelfDragOp = null
        currentDragSourcePaths = paths
        handleDragEnter(paths, toViewportPosition(event.position))
      } else if (type === 'over') {
        handleDragOver(toViewportPosition(event.position))
      } else if (type === 'drop') {
        // `handleDrop` consumes the recorded self-drag identity (if any) while
        // the self-drag flag is still set, BEFORE the resets below clear it. Only an
        // external drop's paths can fail to cross (a self-drag's come from app state).
        if (event.refused > 0 && !getIsDraggingFromSelf()) {
          refuseUncrossedDrop(event.paths.length + event.refused)
        } else {
          handleDrop(event.paths, toViewportPosition(event.position), event.rightButton === true)
        }
        resetDraggingFromSelf()
        clearSelfDragFingerprint()
        // Terminal: a new drag re-records its own identity. Cleared here (not on
        // 'leave') so a self-drag that exits and re-enters the window keeps its
        // identity for the eventual in-window drop — same lifecycle as the
        // fingerprint. On 'leave' the self-drag flag is reset, so a lingering
        // record can't be consumed unless re-entry restores the flag.
        clearSelfDragIdentity()
        void endSelfDragSession()
        promiseDrops.endDrag()
        externalDragHasLargeImage = false
        currentDragSourcePaths = []
        lastDragPosition = null
        lastPushedSelfDragOp = null
      } else {
        // 'leave': cursor left the window or drag was cancelled
        endHover()
        resetDraggingFromSelf()
        // Do NOT call endSelfDragSession() here; the native swizzle needs
        // SELF_DRAG_ACTIVE + rich image path to swap images on window exit.
        // State is cleaned up when startDrag resolves (finally block) or on drop.
        promiseDrops.endDrag()
        externalDragHasLargeImage = false
        currentDragSourcePaths = []
        lastDragPosition = null
        // lastPushedSelfDragOp resets on the next enter. Do NOT clear the fingerprint
        // here; that's the key to re-entry detection
      }
    })
  }

  /** Unsubscribes the three listeners and stops modifier tracking. Called from `onDestroy`. */
  function cleanup(): void {
    unlistenDragImageSize?.()
    unlistenDragModifiers?.()
    unlistenDragDrop?.()
    promiseDrops.cleanup()
    tabSpring.cancel()
    stopDragAutoScroll()
    stopModifierTracking()
  }

  return {
    init,
    cleanup,
    /** Live getter for the active drop-target pane (drives the `drop-target-active` class). */
    getDropTargetPane: () => dropTargetPane,
    getDropTargetTabId: () => dropTargetTabId,
    // Handlers exposed for characterization tests.
    handleFileDrop,
    destinationIn,
    extractFolderName,
    buildOverlayFileInfos,
    resolveTargetDisplayName,
    handleDragEnter,
    targetPathOf,
    handleDragOver,
    runDragAutoScrollFrame,
    stopDragAutoScroll,
    pushSelfDragOpIfChanged,
    handleDrop,
    clearDropTargets,
  }
}
