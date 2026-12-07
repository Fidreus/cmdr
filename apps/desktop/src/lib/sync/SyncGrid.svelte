<script lang="ts">
    /**
     * Synchronize folders' list: a `ColumnList` treegrid over the session's windows, laid out as
     * Total Commander's: Name, Size, Modified | the action | Modified, Size, Name. Folder rows are
     * grey bars that open and close (← →, or the chevron); each row's arrow says what the run
     * does, its words say it again for a screen reader (verdict, action, why it's undecided,
     * changed, selected), and color is never the only cue. Clicking the arrow moves the row to its
     * next choice (`SyncRow.choices`, the backend's; C does the same); right-click opens the row
     * keys as a menu.
     *
     * Renders only: the rows, their order, and their actions are the backend's
     * (`sync-grid.svelte.ts` pages them); the words are `sync-labels.ts`.
     */
    import { onDestroy } from 'svelte'
    import ColumnList from '#lib/ui/ColumnList.svelte'
    import {
        columnListProps,
        type ColumnListApi,
        type ColumnListColumn,
        type ColumnListRowAria,
    } from '#lib/ui/column-list-types.js'
    import DateLabel from '#lib/ui/DateLabel.svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import Menu from '#lib/ui/Menu.svelte'
    import ShortcutChip from '#lib/ui/ShortcutChip.svelte'
    import Size from '#lib/ui/Size.svelte'
    import { createMenu } from '#lib/ui/menu-controller.svelte.js'
    import type { MenuItem, MenuRowContext } from '#lib/ui/menu-types.js'
    import { nextTreeCursor, treeCursorKeyOf } from '#lib/ui/tree-cursor.js'
    import { claimKey } from '#lib/shortcuts/claim-key.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { shortcutAsText } from '#lib/shortcuts/reactive-shortcuts.svelte.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { joinSentences } from '#lib/intl/sentence-join.js'
    import type { SyncRow, SyncSide } from '#lib/tauri-commands/sync.js'
    import { actionGlyph, actionWords, isTroubleVerdict, undecidedText, verdictWords, winningSide } from './sync-labels'
    import { rowMenuSections, type RowMenuPick } from './row-menu'
    import type { SyncKeyIntent } from './sync-keys'
    import type { SyncState } from './sync-state.svelte'

    interface Props {
        tool: SyncState
        /** A row key picked from the right-click menu; the dialog runs it as it runs the key. */
        onIntent: (intent: SyncKeyIntent) => void
        /** A press on the list that didn't happen (a folder that won't open), worded. */
        onRefusal: (words: string) => void
    }

    const { tool, onIntent, onRefusal }: Props = $props()

    const grid = $derived(tool.grid)
    let list: ColumnListApi | undefined = $state()
    /** The modifiers of the click the list is about to report as a cursor move. */
    let clickModifiers: { extend: boolean; toggle: boolean } | null = null

    const menu = createMenu<RowMenuPick>({
        getSections: () => {
            const row = grid.rowAt(grid.cursorIndex)
            return row === undefined
                ? []
                : rowMenuSections(row, {
                      copyToRight: tString('commands.synchronizeFoldersCopyToRight.label'),
                      copyToLeft: tString('commands.synchronizeFoldersCopyToLeft.label'),
                      delete: tString('commands.synchronizeFoldersDelete.label'),
                      skip: tString('commands.synchronizeFoldersSkip.label'),
                      reset: tString('commands.synchronizeFoldersResetAction.label'),
                      reverse: tString('commands.synchronizeFoldersReverse.label'),
                      viewLeft: tString('commands.synchronizeFoldersViewLeft.label'),
                      viewRight: tString('commands.synchronizeFoldersViewRight.label'),
                      compareByContent: tString('commands.synchronizeFoldersCompareByContent.label'),
                  })
        },
        onSelect: (item: MenuItem<RowMenuPick>) => {
            if (item.data) onIntent(item.data.intent)
        },
    })

    onDestroy(() => {
        menu.destroy()
    })

    /** A row's place among its siblings, from the rows held (the window answers no sibling counts). */
    function siblingsOf(index: number, row: SyncRow): { setSize: number; posInSet: number } {
        let before = 0
        for (let at = index - 1; at >= 0; at--) {
            const above = grid.rowAt(at)
            if (above === undefined || above.depth < row.depth) break
            if (above.depth === row.depth) before++
        }
        let after = 0
        for (let at = index + 1; at < grid.count; at++) {
            const below = grid.rowAt(at)
            if (below === undefined || below.depth < row.depth) break
            if (below.depth === row.depth) after++
        }
        return { setSize: before + after + 1, posInSet: before + 1 }
    }

    function rowAria(row: SyncRow): ColumnListRowAria {
        const index = grid.indexOfItem(row.itemId)
        return {
            level: row.depth + 1,
            expanded: row.isFolder && row.hasChildren ? row.expanded : undefined,
            ...siblingsOf(index, row),
        }
    }

    /** Opens or shuts a folder; a problem goes to the dialog, which shows it on the cursor row. */
    async function openOrShut(row: SyncRow, expanded: boolean): Promise<void> {
        const problem = await tool.setExpanded(row, expanded)
        if (problem !== null) onRefusal(problem)
    }

    function moveCursor(index: number): void {
        grid.setCursor(index)
        list?.scrollIndexIntoView(index)
    }

    /** ← and → open, shut, and step through folders (`tree-cursor.ts`); the rest bubble to the dialog. */
    function onKeydown(event: KeyboardEvent): void {
        clickModifiers = null
        const key = treeCursorKeyOf(event)
        if (key === null) return
        claimKey(event)
        const from = grid.cursorIndex
        const row = grid.rowAt(from)
        const action = nextTreeCursor(key, {
            from,
            row: row === undefined ? undefined : { level: row.depth + 1, expanded: row.isFolder && row.hasChildren ? row.expanded : undefined },
            count: grid.count,
            parentIndex: grid.parentIndexOf(from),
        })
        if (action === null || row === undefined) return
        if (action.kind === 'expand' || action.kind === 'collapse') void openOrShut(row, action.kind === 'expand')
        else if (action.kind === 'move') moveCursor(action.index)
    }

    function rememberClick(event: MouseEvent): void {
        clickModifiers = { extend: event.shiftKey, toggle: event.metaKey || event.ctrlKey }
    }

    function onCursorChange(index: number): void {
        const how = clickModifiers ?? {}
        clickModifiers = null
        grid.setCursor(index, how)
    }

    /** How a side's name reads: in trouble, going away, the newer (or only) copy, or the one it replaces. */
    function nameTone(row: SyncRow, side: SyncSide): 'trouble' | 'deleted' | 'winner' | 'quiet' | 'plain' {
        if (isTroubleVerdict(row.verdict)) return 'trouble'
        if (row.action === (side === 'left' ? 'deleteLeft' : 'deleteRight')) return 'deleted'
        if (row.isFolder) return 'plain'
        return winningSide(row.verdict) === side ? 'winner' : 'quiet'
    }

    /** What a screen reader hears for the row beyond its names: the verdict, the action, the marks. */
    function rowWords(row: SyncRow, index: number): string {
        const words = [verdictWords(row.verdict), actionWords(row.action)]
        if (row.undecidedReason !== null) words.push(undecidedText(row.undecidedReason))
        if (row.userChanged) words.push(tString('sync.row.changed'))
        if (holdsUnlisted(row)) words.push(tString('sync.row.holdsUnlisted'))
        if (grid.isSelected(index)) words.push(tString('sync.row.selected'))
        return joinSentences(words)
    }

    /** A folder holding what the list doesn't show (hidden items, system files): a sync keeps it. */
    function holdsUnlisted(row: SyncRow): boolean {
        return row.left?.holdsUnlisted === true || row.right?.holdsUnlisted === true
    }

    /**
     * The action cell's tooltip, a line each: the action, why it's undecided (or couldn't be
     * compared), why a folder stays when it does, and, where the arrow cycles, what a click does
     * (with its key beside it).
     */
    function actionTip(row: SyncRow): { text: string; shortcut?: string } {
        const lines = [actionWords(row.action)]
        if (row.undecidedReason !== null) lines.push(undecidedText(row.undecidedReason))
        if (holdsUnlisted(row)) lines.push(tString('sync.row.holdsUnlisted'))
        if (!canCycle(row)) return { text: lines.join('\n') }
        lines.push(tString(row.action === 'undecided' ? 'sync.row.clickToChoose' : 'sync.row.clickToChange'))
        return { text: lines.join('\n'), shortcut: shortcutAsText('synchronizeFolders.cycleAction', 'tooltip') }
    }

    /** The arrow is a button where the row has something else to pick. */
    function canCycle(row: SyncRow): boolean {
        return row.choices.length > 1
    }

    /**
     * A click on a row's arrow: its next choice. On a selected row the selection takes it too and
     * stays (as the right-click menu does); elsewhere the row takes the cursor first. A ⇧ or ⌘
     * click selects, as anywhere on the row.
     */
    function cycle(event: MouseEvent, index: number): void {
        if (event.shiftKey || event.metaKey || event.ctrlKey) return
        if (grid.isSelected(index)) {
            event.stopPropagation()
            clickModifiers = null
            onIntent({ kind: 'row', action: 'cycle', lead: index })
            return
        }
        grid.setCursor(index)
        onIntent({ kind: 'row', action: 'cycle' })
    }

    function sideHeader(side: SyncSide, column: string): string {
        return tString('sync.column.side', { side, column: column.toLowerCase() })
    }

    const columns: ColumnListColumn<SyncRow>[] = $derived([
        { id: 'leftName', label: tString('sync.column.name'), header: leftNameHeader, width: { kind: 'share', minPx: 140 }, clip: false, cell: leftNameCell },
        { id: 'leftSize', label: tString('sync.column.size'), header: leftSizeHeader, width: { kind: 'fixed', ch: 9 }, align: 'end', tone: 'secondary', cell: leftSizeCell },
        { id: 'leftDate', label: tString('sync.column.modified'), header: leftDateHeader, width: { kind: 'fixed', ch: 16 }, tone: 'secondary', cell: leftDateCell },
        { id: 'action', label: tString('sync.column.action'), labelHidden: true, width: { kind: 'fixed', px: 40 }, clip: false, cell: actionCell },
        { id: 'rightDate', label: tString('sync.column.modified'), header: rightDateHeader, width: { kind: 'fixed', ch: 16 }, tone: 'secondary', cell: rightDateCell },
        { id: 'rightSize', label: tString('sync.column.size'), header: rightSizeHeader, width: { kind: 'fixed', ch: 9 }, align: 'end', tone: 'secondary', cell: rightSizeCell },
        { id: 'rightName', label: tString('sync.column.name'), header: rightNameHeader, width: { kind: 'share', minPx: 140 }, clip: false, cell: rightNameCell },
    ])
</script>

{#snippet headerWord(side: SyncSide, word: string)}
    <span aria-hidden="true">{word}</span><span class="sr-only">{sideHeader(side, word)}</span>
{/snippet}
{#snippet leftNameHeader()}{@render headerWord('left', tString('sync.column.name'))}{/snippet}
{#snippet leftSizeHeader()}{@render headerWord('left', tString('sync.column.size'))}{/snippet}
{#snippet leftDateHeader()}{@render headerWord('left', tString('sync.column.modified'))}{/snippet}
{#snippet rightDateHeader()}{@render headerWord('right', tString('sync.column.modified'))}{/snippet}
{#snippet rightSizeHeader()}{@render headerWord('right', tString('sync.column.size'))}{/snippet}
{#snippet rightNameHeader()}{@render headerWord('right', tString('sync.column.name'))}{/snippet}

{#snippet nameCell(row: SyncRow, side: SyncSide)}
    {@const entry = row[side]}
    <span class="name" class:is-folder={row.isFolder} style:padding-left="calc({row.depth} * var(--spacing-lg))">
        {#if side === 'left'}
            <!-- A pointer target only: the row (the grid's active descendant) takes → and ←. -->
            <span
                class="disclosure"
                class:is-open={row.expanded}
                aria-hidden="true"
                onclick={() => {
                    void openOrShut(row, !row.expanded)
                }}
            >
                {#if row.isFolder && row.hasChildren}<Icon name="chevron-right" size={12} />{/if}
            </span>
        {/if}
        {#if entry !== null}
            {@const tone = nameTone(row, side)}
            <span class="kind-icon" aria-hidden="true">
                <Icon name={entry.kind === 'dir' ? (row.expanded ? 'folder-open' : 'folder') : 'file'} size={14} />
            </span>
            <span
                class="label"
                class:is-trouble={tone === 'trouble'}
                class:is-deleted={tone === 'deleted'}
                class:is-quiet={tone === 'quiet'}
                use:tooltip={{ text: entry.name, overflowOnly: true }}>{entry.name}</span>
        {/if}
    </span>
{/snippet}

{#snippet leftNameCell({ row }: { row: SyncRow })}{@render nameCell(row, 'left')}{/snippet}
{#snippet rightNameCell({ row }: { row: SyncRow })}{@render nameCell(row, 'right')}{/snippet}
{#snippet leftSizeCell({ row }: { row: SyncRow })}{#if row.left?.kind !== 'dir'}<Size bytes={row.left?.size} />{/if}{/snippet}
{#snippet rightSizeCell({ row }: { row: SyncRow })}{#if row.right?.kind !== 'dir'}<Size bytes={row.right?.size} />{/if}{/snippet}
{#snippet leftDateCell({ row }: { row: SyncRow })}{#if row.left?.kind !== 'dir'}<DateLabel modifiedAt={row.left?.mtime} />{/if}{/snippet}
{#snippet rightDateCell({ row }: { row: SyncRow })}{#if row.right?.kind !== 'dir'}<DateLabel modifiedAt={row.right?.mtime} />{/if}{/snippet}

{#snippet actionGlyphMarks(row: SyncRow)}
    <Icon name={actionGlyph(row).icon} size={16} aria-hidden="true" />
    {#if row.userChanged}<span class="changed-mark" aria-hidden="true"></span>{/if}
{/snippet}

{#snippet actionCell({ row, index }: { row: SyncRow; index: number })}
    {@const glyph = actionGlyph(row)}
    <span class="action-cell">
        {#if canCycle(row)}
            <!-- Out of the tab order: the treegrid holds focus, and C is the keyboard's road. -->
            <button
                type="button"
                tabindex="-1"
                class="action is-button"
                data-tone={glyph.tone}
                data-lean={glyph.lean}
                class:is-selected-row={grid.isSelected(index)}
                class:is-folder-row={row.isFolder}
                aria-label={tString('sync.row.changeAction', { action: actionWords(row.action) })}
                use:tooltip={actionTip(row)}
                onclick={(event) => {
                    cycle(event, index)
                }}
            >
                {@render actionGlyphMarks(row)}
            </button>
        {:else}
            <span
                class="action"
                data-tone={glyph.tone}
                data-lean={glyph.lean}
                class:is-selected-row={grid.isSelected(index)}
                class:is-folder-row={row.isFolder}
                use:tooltip={actionTip(row)}
            >
                {@render actionGlyphMarks(row)}
            </span>
        {/if}
        <span class="sr-only">{rowWords(row, index)}</span>
    </span>
{/snippet}

<!-- Rows are the treegrid's; this wrapper only reads a click's modifiers (⇧ extends, ⌘ toggles)
     before the list reports the cursor move. The treegrid inside is the keyboard path. -->
<div class="sync-grid" onclickcapture={rememberClick}>
    <ColumnList
        bind:this={list}
        {...columnListProps({
            columns,
            rows: grid.rows,
            semantics: 'treegrid',
            rowAria,
            ariaLabel: tString('sync.list.label'),
            cursorIndex: grid.cursorIndex,
            onCursorChange,
            onKeydown,
            onRowContextMenu: ({ index, event }) => {
                if (!grid.isSelected(index)) grid.setCursor(index)
                menu.openAt({ x: event.clientX, y: event.clientY })
            },
        })}
    />
</div>

<Menu {menu} ariaLabel={tString('sync.list.label')} minWidth={240}>
    {#snippet trailing(ctx: MenuRowContext<RowMenuPick>)}
        {#if ctx.item.data}<ShortcutChip commandId={ctx.item.data.commandId} clickable={false} size="sm" />{/if}
    {/snippet}
</Menu>

<style>
    .sync-grid {
        display: flex;
        flex-direction: column;
        flex: 1 1 auto;
        min-height: 0;
    }

    /* Folder rows are quiet grey bars, Total Commander's look; the cursor's accent still wins. */
    .sync-grid :global(.column-list-row:has(.is-folder-row):not(.is-under-cursor)) {
        background: var(--color-bg-tertiary);
    }

    .sync-grid :global(.column-list-row:has(.is-selected-row):not(.is-under-cursor)) {
        background: var(--color-accent-subtle);
    }

    /* The tree's name cell: indent (inline), chevron, kind glyph, then the name. */
    .name {
        display: flex;
        gap: var(--spacing-xs);
        align-items: center;
        width: 100%;
        min-width: 0;
    }

    .disclosure,
    .kind-icon {
        display: inline-flex;
        flex: none;
        color: var(--color-text-tertiary);
    }

    .disclosure {
        place-content: center;
        place-items: center;
        inline-size: var(--spacing-md);
        block-size: var(--spacing-md);
    }

    @media (prefers-reduced-motion: no-preference) {
        .disclosure {
            transition: transform var(--transition-base);
        }
    }

    .is-open {
        transform: rotate(90deg);
    }

    .label {
        flex: 1 1 0;
        min-width: 0;
        overflow: hidden;
        white-space: nowrap;
        text-overflow: ellipsis;
    }

    .is-folder .label {
        font-weight: var(--font-weight-medium);
    }

    /* The newer copy, or the only one, reads at full strength; the side it replaces is quieter. */
    .label.is-quiet {
        color: var(--color-text-secondary);
    }

    .label.is-trouble {
        color: var(--color-warning-text);
    }

    /* What the run takes away: struck through, in the danger tone (the × in the middle says it too). */
    .label.is-deleted {
        color: var(--color-error-text);
        text-decoration: line-through;
    }

    .action-cell {
        display: flex;
        width: 100%;
    }

    .action {
        position: relative;
        display: flex;
        align-items: center;
        justify-content: center;
        width: 100%;
    }

    /* The arrow as a button: no chrome of its own, a quiet well on hover so it reads as clickable. */
    .action.is-button {
        padding: 0;
        border: none;
        border-radius: var(--radius-sm);
        background: none;
        font: inherit;
        cursor: default;
    }

    .action.is-button:hover {
        background: var(--color-tint-hover);
    }

    .action[data-lean='left'] {
        justify-content: flex-start;
    }

    .action[data-lean='right'] {
        justify-content: flex-end;
    }

    /* The copy arrows wear the show filters' colors, so → and ← read as one system above and in the list. */
    .action[data-tone='toRight'] {
        color: var(--color-sync-to-right);
    }

    .action[data-tone='toLeft'] {
        color: var(--color-sync-to-left);
    }

    .action[data-tone='delete'] {
        color: var(--color-error-text);
    }

    .action[data-tone='attention'] {
        color: var(--color-warning-text);
    }

    .action[data-tone='quiet'] {
        color: var(--color-text-tertiary);
    }

    /* The person's own choice: a small dot in the arrow cell's corner (the words say it too). */
    .changed-mark {
        position: absolute;
        top: 0;
        right: 0;
        width: var(--spacing-xs);
        height: var(--spacing-xs);
        border-radius: 50%;
        background: var(--color-accent);
    }
</style>
