<script lang="ts">
    /**
     * One aligned display ROW of the diff: a left cell and a right cell, or one fold row.
     *
     * Everything shown here is a FACT the backend states on the row (`kind`, a cell's `lineNumber`,
     * `inline`, `continues`, `eol`); nothing is inferred. A `null` cell is a FILLER: the other side
     * has a line here and this one doesn't, so it draws hatching and no gutter. The gutter's marker
     * (`−`, `+`, `~`) is decoration, `aria-hidden`; the visually-hidden word beside it is what a
     * screen reader gets, so the meaning never rides on the glyph or the colour alone.
     *
     * Horizontal scroll isn't this component's: each column scrolls on its own, and the view hands
     * the offsets down as `--spacing-compare-scroll-left-left` / `--spacing-compare-scroll-left-right`.
     */
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import Button from '#lib/ui/Button.svelte'
    import type { CompareCell, CompareRow, CompareSide, LineEnding } from '#lib/tauri-commands/index.js'
    import { segmentLine } from '../viewer/line-segments'
    import { differsOnlyByEol } from './compare-text'

    interface Props {
        /** `undefined` while the row hasn't arrived: an empty placeholder keeps the scroll height honest. */
        row: CompareRow | undefined
        /** 0-based display row, read back off `data-row`. */
        rowNumber: number
        /** Gutter width in `ch`, sized by the view off the file's line count. */
        gutterWidth: number
        /** Expands the fold row `foldId` (the view adds it to `expandedFolds`). */
        onExpandFold: (foldId: number) => void
    }

    const { row, rowNumber, gutterWidth, onExpandFold }: Props = $props()

    /** Which side's colour a cell takes: the left of a changed pair reads as removed, the right as added. */
    type Tone = 'added' | 'removed' | 'plain'

    function toneOf(side: CompareSide, kind: CompareRow['kind']): Tone {
        if (kind === 'equal' || kind === 'fold') return 'plain'
        if (kind === 'changed') return side === 'left' ? 'removed' : 'added'
        return kind === 'removed' ? 'removed' : 'added'
    }

    function markerOf(kind: CompareRow['kind'], tone: Tone): string {
        if (kind === 'changed') return '~'
        if (tone === 'removed') return '−'
        return tone === 'added' ? '+' : ''
    }

    function wordOf(kind: CompareRow['kind'], tone: Tone): string {
        if (kind === 'changed') return tString('compare.text.row.changed')
        if (tone === 'removed') return tString('compare.text.row.removed')
        return tone === 'added' ? tString('compare.text.row.added') : ''
    }

    function eolLabel(eol: LineEnding | null): string {
        if (eol === 'crLf') return tString('compare.text.row.eol.crLf')
        if (eol === 'lf') return tString('compare.text.row.eol.lf')
        return eol === 'none' ? tString('compare.text.row.eol.none') : ''
    }

    function segmentsOf(cell: CompareCell) {
        return segmentLine(
            cell.text,
            cell.inline.map((range) => ({ column: range.start, length: range.len, active: false })),
            null,
        )
    }

    const showEol = $derived(row !== undefined && differsOnlyByEol(row))
</script>

{#snippet cellView(cell: CompareCell | null, side: CompareSide, kind: CompareRow['kind'])}
    {@const tone = toneOf(side, kind)}
    {#if cell === null}
        <div class="cell filler" data-side={side} aria-hidden="true"></div>
    {:else}
        <div class="cell" class:added={tone === 'added'} class:removed={tone === 'removed'} data-side={side}>
            <span class="gutter" style="width: {gutterWidth}ch" aria-hidden="true"
                ><span class="number">{cell.lineNumber === null ? '' : cell.lineNumber + 1}</span><span class="marker"
                    >{markerOf(kind, tone)}</span
                ></span
            >{#if wordOf(kind, tone)}<span class="sr-only">{wordOf(kind, tone)}</span>{/if}
            <span class="text"
                ><span class="text-inner"
                    >{#each segmentsOf(cell) as seg, segIdx (segIdx)}{#if seg.highlight}<span class="inline"
                                >{seg.text}</span
                            >{:else}{seg.text}{/if}{/each}{#if showEol}<span class="sr-only"
                            >{tString('compare.text.row.eolPrefix')}</span
                        ><span class="eol-tag">{eolLabel(cell.eol)}</span>{/if}{#if cell.continues}<span
                            class="row-continues"
                            aria-hidden="true"
                            use:tooltip={tString('viewer.row.continuesTooltip')}
                        ></span
                        ><span class="sr-only">{tString('viewer.row.continuesLabel')}</span>{/if}</span
                ></span
            >
        </div>
    {/if}
{/snippet}

{#if row === undefined}
    <div class="row placeholder" data-row={rowNumber} aria-hidden="true"></div>
{:else if row.kind === 'fold' && row.fold !== null}
    {@const fold = row.fold}
    <div class="row fold" data-row={rowNumber}>
        <Button
            size="mini"
            tooltipContent={tString('compare.text.row.foldTooltip')}
            onclick={() => {
                onExpandFold(fold.foldId)
            }}>{tString('compare.text.row.fold', { count: fold.hiddenLines })}</Button
        >
    </div>
{:else}
    <div class="row" data-row={rowNumber}>
        {@render cellView(row.left, 'left', row.kind)}
        {@render cellView(row.right, 'right', row.kind)}
    </div>
{/if}

<style>
    .row {
        display: grid;
        grid-template-columns: 1fr 1fr;
        /* Stays in sync with `compareRowHeight()` in `compare-text.ts` via the `--font-scale` root variable. */
        height: calc(18px * var(--font-scale));
        line-height: calc(18px * var(--font-scale));
    }

    .row.fold {
        display: flex;
        align-items: center;
        justify-content: center;
        background: var(--color-bg-secondary);
        border-block: 1px solid var(--color-border-subtle);
    }

    .cell {
        display: flex;
        min-width: 0;
    }

    .cell[data-side='right'] {
        border-left: 1px solid var(--color-border-subtle);
    }

    .cell.added {
        background: var(--color-diff-added-bg);
    }

    .cell.removed {
        background: var(--color-diff-removed-bg);
    }

    /* The other side has no line here: hatching, drawn from a token so the dark and Increase contrast looks follow. */
    .cell.filler {
        background: repeating-linear-gradient(
            -45deg,
            var(--color-diff-filler) 0 1px,
            transparent 1px 6px
        );
        background-color: var(--color-bg-secondary);
    }

    .gutter {
        display: flex;
        flex-shrink: 0;
        box-sizing: content-box;
        padding: 0 var(--spacing-xs);
        color: var(--color-text-tertiary);
        user-select: none;
        -webkit-user-select: none;
    }

    .number {
        flex: 1;
        text-align: right;
    }

    .marker {
        width: 2ch;
        text-align: center;
    }

    .text {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        user-select: text;
        -webkit-user-select: text;
    }

    .text-inner {
        display: inline-block;
        /* Pairs with `COMPARE_TAB_SIZE` in `compare-text.ts`, which sizes the horizontal scrollbars in columns. */
        tab-size: 4;
        white-space: pre;
        color: var(--color-text-primary);
    }

    .cell[data-side='left'] .text-inner {
        /* stylelint-disable-next-line csstools/value-no-unknown-custom-properties -- set per render by `CompareTextView` on its layer */
        transform: translateX(calc(-1px * var(--spacing-compare-scroll-left-left)));
    }

    .cell[data-side='right'] .text-inner {
        /* stylelint-disable-next-line csstools/value-no-unknown-custom-properties -- set per render by `CompareTextView` on its layer */
        transform: translateX(calc(-1px * var(--spacing-compare-scroll-left-right)));
    }

    .inline {
        border-radius: var(--radius-xs);
    }

    .removed .inline {
        background: var(--color-diff-removed-inline-bg);
    }

    .added .inline {
        background: var(--color-diff-added-inline-bg);
    }

    /* Increase contrast: the inline spans gain an outline, so they don't hang on a tint step alone. */
    :global(html.increase-contrast) .inline {
        outline: 1px solid var(--color-text-secondary);
        outline-offset: -1px;
    }

    .eol-tag {
        margin-left: var(--spacing-xs);
        padding: 0 var(--spacing-xs);
        border-radius: var(--radius-xs);
        background: var(--color-bg-tertiary);
        color: var(--color-text-primary);
        font-size: var(--font-size-xs);
        user-select: none;
        -webkit-user-select: none;
    }

    /* The viewer's continuation convention (`routes/viewer/ViewerRow.svelte`): this break is Cmdr's, not the file's. */
    .row-continues {
        display: inline-block;
        margin-left: var(--spacing-xs);
        padding: 0 var(--spacing-xs);
        border-radius: var(--radius-xs);
        background: var(--color-bg-tertiary);
        color: var(--color-text-primary);
        user-select: none;
        -webkit-user-select: none;
    }

    .row-continues::after {
        content: '⏎';
    }
</style>
