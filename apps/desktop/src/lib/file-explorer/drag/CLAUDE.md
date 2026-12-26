# Drag and drop

Native drag-and-drop for files: dragging out to other apps, receiving drops from external sources, and pane-to-pane
drags. macOS (wry plus a swizzle) and Windows (OLE, DETAILS § Windows); Linux takes drops but can't drag out.

## Module map

- `drag-drop-controller.svelte.ts`: the pane's side, created by `DualPaneExplorer`: Tauri's drop events, highlight,
  auto-scroll, the self-drag identity it consumes.
- `drag-drop.ts`: press tracking, threshold, drag start; records self-drag identity. `touch-hold.ts`: a held touch arms
  it (DETAILS § Touch drags).
- `drop-target-hit-testing.ts` / `drop-operation.ts` / `drop-destination.ts`: pure: what's under the cursor (row, tab,
  pane), Move or Copy, and `judgeDrop`, whether it lands and where. `drop-transfer.ts` opens the dialog.
- `tab-spring.ts`: a drag held over a tab opens it.
- `drag-auto-scroll.ts`, `DragOverlay.svelte` + `drag-overlay.svelte.ts`, `drag-image-renderer.ts`: scroll bands, cursor
  label, canvas drag preview.
- `drag-analytics.ts`: `drop_received` (every `handleDrop` arm, refusals too), `drag_out_completed`.
- Browser-image (file-promise) drops: `promise-drop*.ts`, backend `src-tauri/src/drop_in/`.
- Backend: `native_drag.rs` (+ `native_drag/type_plan.rs`), `commands/file_system/drag/` (its macOS arm in
  `platform/macos.rs`), `drag_image_detection.rs`, `drag_image_swap.rs`.

## Must-knows

- **Pasteboard layout is decided ONCE per drag session by the source volume's locality, never per item**
  (`native_drag/type_plan.rs::plan_pasteboard_items`). Local sessions match Finder, ❌ no `public.utf8-plain-text`
  ([issue #28](https://github.com/getcmdr/cmdr/issues/28)). Virtual ones (MTP, search results, archive insides, ❌ NOT
  direct SMB) offer only an `NSFilePromiseProvider`.
- **In-app drops never trust the pasteboard round-trip.** MTP paths are volume-relative and come back from wry looking
  local, so the dialog reads 0 bytes. `drag-drop.ts::recordSelfDragIdentity` stamps the true source at drag start; the
  drop consumes it via `consumableSelfDragIdentity()` ONLY for an in-flight self-drag from a REGISTERED backend-real
  volume, so a search-results drag falls through to the resolver. `FullList`/`BriefList` need `sourceVolumeId` and
  `sourceTab`.
- **Hover and drop both ask `judgeDrop`**, ❌ never a rule in one of them. A drop is a no-op only on the TAB the drag
  started in, ❌ not the focused pane: a drag opens tabs.
- **A drop's `DropDestination` (volume, path, pane) is captured at the drop**, ❌ never re-read from a pane or tab
  later: promised files land late.
- **A tab switch unmounts the pane mid-drag.** ❌ Nothing on a view's or `FilePane`'s unmount may call
  `cancelDragTracking` or `endNativeDrag` (DETAILS § "Holding a drag over a tab opens it").
- **`clearSelfDragIdentity()` must NOT run on `'leave'`** (only `cancelDragTracking` and the webview `'drop'` branch).
  Re-entry restores the self-drag flag via the fingerprint, and needs the record.
- **Always publish `NSFilenamesPboardType` explicitly on the first dragging item for local sessions**, or self-drag
  re-entry panics in stock wry. Drop only once wry ships [wry#1723](https://github.com/tauri-apps/wry/pull/1723).
- **Source op mask must be permissive (`Copy | Link | Generic | Move`)**: terminals only accept `Copy`, so a Move-only
  mask makes them reject the drop.
- **`public.file-url` must be set with `setString:` (the URL's `absoluteString`), not `setPropertyList:`**, whose value
  AppKit can't parse.
- **Drop runs the shared destination guard (`pane/file-operations/transfer-entry.ts::checkTransferDestinationGuard`)
  FIRST**, so F5/F6, paste, and drop refuse the same destinations.
- **`resolveSourceVolumeId` NEVER ships a knowingly-wrong id**: unknown is `root`, ❌ never `destVolumeId` (0 bytes).
- **An empty-paths external drop is never a `transfer`**: a promise drop (Copy dialog once the files land) or
  `nothingUsable`. DETAILS § "Drops from other apps".
- **Keep the swizzle's `catch_unwind` guards**: a panic across FFI mid-drag crashes the app.
- **Windows: a drop answers its source Copy at most**, ❌ never Move (the source may delete the originals before the
  dialog). Positions are physical pixels until the door. DETAILS § Windows (right-button drags too).
- **`startDrag()` resolves before macOS delivers drag events.** Don't clear self-drag state (rich image path, active
  flag) from async JS after `startDrag`; only `endSelfDragSession()` on drop/leave clears it. Each drag owns its temp
  PNG (`cmdr-drag-*.png`) for the whole session; ❌ never a shared name (DETAILS § Gotchas). A rejecting start goes
  through `endDragOnFailure` (WARN, not an error report).

Architecture, flows, and decision detail: `DETAILS.md`. Read it before any non-trivial work here: editing, planning,
reorganizing, or advising.
