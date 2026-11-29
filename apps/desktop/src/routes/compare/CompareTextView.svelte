<script lang="ts">
    /**
     * The aligned two-column diff: ONE vertical scroller over display rows, each row holding both
     * sides, so the two columns scroll together by construction (there is no sync to drift).
     *
     * Virtualised on the viewer's raw-view recipe: a spacer gives the scrollbar its height, a
     * sticky viewport-sized layer holds only the rows on screen (plus a small margin), and the
     * rows ride a `translateY` that carries the sub-row remainder. Past `MAX_RAW_SCROLL_HEIGHT`
     * one scrollbar pixel spans many rows, so the wheel and keys step whole rows themselves
     * (`scaled`; the helpers are `../viewer/raw-byte-view.ts`, given this view's row height).
     *
     * Each column scrolls sideways on its OWN: the offsets land on the layer as CSS variables the
     * cells translate by, and the two scrollbars live in the sticky layer so they stay on screen
     * however far down the file is.
     */
    import { onMount, untrack } from 'svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import LinkButton from '#lib/ui/LinkButton.svelte'
    import type { CompareLayout } from '#lib/tauri-commands/index.js'
    import {
        clampRawTopRow,
        firstRawRow,
        isRawScrollScaled,
        MAX_RAW_SCROLL_HEIGHT,
        rawKeyTopRow,
        scrollTopForRawRow,
        wheelRowStep,
    } from '../viewer/raw-byte-view'
    import { focusQuietly } from '../viewer/quiet-focus'
    import CompareRow from './CompareRow.svelte'
    import { createCompareRows, ROW_BLOCK } from './compare-rows.svelte'
    import { changeBlockEnd, changeLineSpan, compareRowHeight, isChangeKind, widestLines } from './compare-text'

    interface Props {
        sessionId: string
        layout: CompareLayout
        /** Bumps on every re-layout (a toggle, a fold expansion): the cached rows mean something else now. */
        layoutVersion: number
        leftName: string
        rightName: string
        onExpandFold: (foldId: number) => void
        /** Reports the first visible row and how many fit, for the ruler's thumb and the change walk. */
        onViewport: (viewport: { topRow: number; viewportRows: number }) => void
    }

    const { sessionId, layout, layoutVersion, leftName, rightName, onExpandFold, onViewport }: Props = $props()

    /** Height of the horizontal scrollbar strip under the rows, in CSS pixels. */
    const HBAR_HEIGHT = 14
    /** Rows drawn beyond each edge of the viewport, so a fast scroll doesn't flash empty. */
    const RENDER_MARGIN = 4
    /** Fetches a change announcement may spend walking to a long change's end. */
    const CHANGE_WALK_PASSES = 5

    let container: HTMLDivElement
    let leftStrip: HTMLDivElement
    let rightStrip: HTMLDivElement
    let viewportHeight = $state(600)
    let scrollTop = $state(0)
    /** The first visible row: the view's one position, which the scrollbar follows when scaled. */
    let topRow = $state(0)
    let scrollLeftLeft = $state(0)
    let scrollLeftRight = $state(0)
    /** The widest line seen per side since the last re-layout, in columns (tabs expanded, wide characters two), monotonic so the scrollbar doesn't jitter. */
    let widest = $state({ left: 0, right: 0 })
    /** The `scrollTop` this view last wrote, so its own echo event doesn't move `topRow`. */
    let ownScrollTop: number | null = null
    let wheelCarry = 0

    const totalRows = $derived(layout.totalRows)
    const rowHeight = $derived(compareRowHeight())
    /** The rows' own height: the sticky layer minus the scrollbar strip. */
    const contentHeight = $derived(Math.max(1, viewportHeight - HBAR_HEIGHT))
    const scaled = $derived(isRawScrollScaled(totalRows, rowHeight))
    const viewportRows = $derived(Math.max(1, Math.floor(contentHeight / rowHeight)))
    const spacerHeight = $derived(Math.min(totalRows * rowHeight, MAX_RAW_SCROLL_HEIGHT) + HBAR_HEIGHT)
    /** Sub-row remainder of the scroll position; zero when scaled, where the top row is the position. */
    const offsetPx = $derived(scaled ? 0 : Math.max(0, scrollTop - topRow * rowHeight))
    const renderFrom = $derived(Math.max(0, topRow - RENDER_MARGIN))
    const renderTo = $derived(
        Math.min(totalRows, topRow + Math.ceil((contentHeight + offsetPx) / rowHeight) + RENDER_MARGIN),
    )
    const renderedIndices = $derived(Array.from({ length: Math.max(0, renderTo - renderFrom) }, (_, i) => renderFrom + i))
    const rowsOffsetPx = $derived(offsetPx + (topRow - renderFrom) * rowHeight)

    const rows = createCompareRows({
        getSessionId: () => sessionId,
        getTotalRows: () => totalRows,
        // A viewport of prefetch each way; the store's blocks are the unit it really asks in.
        getWantedFrom: () => topRow - viewportRows,
        getWantedTo: () => topRow + viewportRows * 2 + RENDER_MARGIN,
    })

    // Gutter digits: at least three, the row count's, and the largest line number drawn so far
    // (a fold hides lines, so the row count alone can undershoot). Monotonic, so it never reflows
    // back and forth while scrolling. +2 for the marker column.
    let seenDigits = $state(3)
    const gutterWidth = $derived(Math.max(seenDigits, String(totalRows).length) + 2)

    // The re-layout effect is created first so it runs before the window effect that refetches.
    let appliedVersion = untrack(() => layoutVersion)
    $effect(() => {
        const version = layoutVersion
        if (version === appliedVersion) return
        appliedVersion = version
        widest = { left: 0, right: 0 }
        rows.reset()
    })

    $effect(() => {
        rows.runWindowEffect()
    })

    $effect(() => {
        const clamped = clampRawTopRow(topRow, viewportRows, totalRows)
        if (clamped !== topRow) {
            topRow = clamped
            syncScrollbar()
        }
    })

    $effect(() => {
        onViewport({ topRow, viewportRows })
    })

    // Measure what the rendered rows hold: the horizontal scrollbars' extent and the gutter's digits.
    $effect(() => {
        const drawn = renderedIndices.map((index) => rows.getRow(index))
        const seen = widestLines(drawn)
        if (seen.left > widest.left || seen.right > widest.right) {
            widest = { left: Math.max(widest.left, seen.left), right: Math.max(widest.right, seen.right) }
        }
        let digits = seenDigits
        for (const row of drawn) {
            for (const cell of [row?.left, row?.right]) {
                if (cell?.lineNumber != null) digits = Math.max(digits, String(cell.lineNumber + 1).length)
            }
        }
        if (digits !== seenDigits) seenDigits = digits
    })

    onMount(() => {
        const resize = new ResizeObserver(() => {
            viewportHeight = container.clientHeight
        })
        resize.observe(container)
        viewportHeight = container.clientHeight
        focusQuietly(container)
        return () => {
            resize.disconnect()
        }
    })

    /** Moves the thumb to `topRow`, remembering the write so its echo event is ignored. */
    function syncScrollbar(): void {
        const target = scrollTopForRawRow(topRow, contentHeight, totalRows, rowHeight)
        container.scrollTop = target
        ownScrollTop = target
        scrollTop = container.scrollTop
    }

    /** Scrolls so `row` is vertically centered where it can be (the edges clamp it); returns the top row that gives. */
    export function scrollToRow(row: number): number {
        topRow = clampRawTopRow(row - Math.floor(viewportRows / 2), viewportRows, totalRows)
        syncScrollbar()
        return topRow
    }

    /** Whether the very first row is itself part of a change. */
    export async function startsWithChange(): Promise<boolean> {
        await rows.ensure(0, 1)
        return isChangeKind(rows.getRow(0)?.kind)
    }

    /**
     * The 1-based lines the change starting at `row` covers, for its announcement: fetches what
     * it needs, and walks on past one fetch for a long change (capped, so a file that is ONE
     * change doesn't read itself out). `null` when the rows never arrived.
     */
    export async function changeLines(row: number): Promise<{ from: number; to: number } | null> {
        let last = row
        for (let pass = 0; pass < CHANGE_WALK_PASSES; pass++) {
            await rows.ensure(last, ROW_BLOCK)
            const end = changeBlockEnd(row, totalRows, (index) => rows.getRow(index))
            if (end === last) break
            last = end
        }
        const span = []
        for (let index = row; index <= last; index++) span.push(rows.getRow(index))
        return changeLineSpan(span)
    }

    export function focus(): void {
        focusQuietly(container)
    }

    function handleScroll(): void {
        scrollTop = container.scrollTop
        if (ownScrollTop !== null && Math.abs(scrollTop - ownScrollTop) < 1) {
            ownScrollTop = null
            return
        }
        ownScrollTop = null
        topRow = firstRawRow(scrollTop, contentHeight, totalRows, rowHeight)
    }

    function scrollColumnBy(side: 'left' | 'right', deltaX: number): void {
        const strip = side === 'left' ? leftStrip : rightStrip
        strip.scrollLeft += deltaX
    }

    function handleWheel(e: WheelEvent): void {
        const sideways = e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)
        if (sideways) {
            // The column under the pointer scrolls; the other keeps its place.
            const bounds = container.getBoundingClientRect()
            const side = e.clientX < bounds.left + bounds.width / 2 ? 'left' : 'right'
            e.preventDefault()
            scrollColumnBy(side, e.shiftKey && e.deltaX === 0 ? e.deltaY : e.deltaX)
            return
        }
        // Scaled, one scrollbar pixel spans many rows, so the wheel steps whole rows itself.
        if (!scaled || e.deltaY === 0) return
        e.preventDefault()
        const step = wheelRowStep({
            deltaY: e.deltaY,
            deltaMode: e.deltaMode,
            viewportRows,
            carry: wheelCarry,
            rowHeight,
        })
        wheelCarry = step.carry
        if (step.rows === 0) return
        topRow = clampRawTopRow(topRow + step.rows, viewportRows, totalRows)
        syncScrollbar()
    }

    function handleKeyDown(e: KeyboardEvent): void {
        if (!scaled || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return
        const next = rawKeyTopRow({ key: e.key, topRow, viewportRows, totalRows })
        if (next === null) return
        e.preventDefault()
        topRow = next
        syncScrollbar()
    }

    const stripWidth = (chars: number): string => `calc(${String(chars)}ch + 4ch)`
</script>

<!-- A focusable scroll region that pages with the keyboard: `role="document"` is right, and its keydown is the point. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
    class="compare-scroller"
    role="document"
    tabindex="0"
    aria-label={tString('compare.text.view.ariaLabel', { leftName, rightName })}
    data-compare-scroller
    bind:this={container}
    onscroll={handleScroll}
    onwheel={handleWheel}
    onkeydown={handleKeyDown}
>
    <div class="spacer" style="height: {spacerHeight}px">
        <div
            class="layer"
            style:height="{viewportHeight}px"
            style:--spacing-compare-scroll-left-left={scrollLeftLeft}
            style:--spacing-compare-scroll-left-right={scrollLeftRight}
            style:--spacing-compare-gutter="calc({gutterWidth}ch + 2 * var(--spacing-xs))"
        >
            <div class="rows-clip" style="height: {contentHeight}px">
                <div class="rows" style="transform: translateY(-{rowsOffsetPx}px)">
                    {#each renderedIndices as index (index)}
                        <CompareRow row={rows.getRow(index)} rowNumber={index} {gutterWidth} {onExpandFold} />
                    {/each}
                </div>
                {#if rows.failed}
                    <div class="read-error" role="alert">
                        {tString('viewer.error.readFailed')}
                        <LinkButton
                            onclick={() => {
                                rows.retry()
                            }}>{tString('viewer.error.retry')}</LinkButton
                        >
                    </div>
                {/if}
            </div>
            <div class="hbars" style="height: {HBAR_HEIGHT}px">
                <div
                    class="hstrip"
                    bind:this={leftStrip}
                    aria-hidden="true"
                    onscroll={() => {
                        scrollLeftLeft = leftStrip.scrollLeft
                    }}
                >
                    <div style="width: {stripWidth(widest.left)}; height: 1px"></div>
                </div>
                <div
                    class="hstrip"
                    bind:this={rightStrip}
                    aria-hidden="true"
                    onscroll={() => {
                        scrollLeftRight = rightStrip.scrollLeft
                    }}
                >
                    <div style="width: {stripWidth(widest.right)}; height: 1px"></div>
                </div>
            </div>
        </div>
    </div>
</div>

<style>
    .compare-scroller {
        flex: 1;
        min-height: 0;
        overflow-x: hidden;
        overflow-y: auto;
        background: var(--color-bg-primary);
        font-family: var(--font-mono), monospace;
        font-size: var(--font-size-sm);
        color: var(--color-text-primary);
        outline: none;
    }

    .compare-scroller:focus-visible:not([data-quiet-focus]) {
        outline: 2px solid var(--color-accent);
        outline-offset: -2px;
    }

    .spacer {
        position: relative;
    }

    .layer {
        position: sticky;
        top: 0;
        display: flex;
        flex-direction: column;
        overflow: hidden;
        /* No scroll yet: the cells translate by these, and each column's scrollbar writes its own. */
        --spacing-compare-scroll-left-left: 0;
        --spacing-compare-scroll-left-right: 0;
    }

    .rows-clip {
        position: relative;
        flex-shrink: 0;
        overflow: hidden;
    }

    .rows {
        will-change: transform;
    }

    /* Two scrollbars, one under each column's text, clear of the gutter. */
    .hbars {
        display: grid;
        grid-template-columns: 1fr 1fr;
        flex-shrink: 0;
        background: var(--color-bg-secondary);
        border-top: 1px solid var(--color-border-subtle);
    }

    .hstrip {
        /* stylelint-disable-next-line csstools/value-no-unknown-custom-properties -- set per render on `.layer` above */
        margin-left: var(--spacing-compare-gutter);
        overflow-x: auto;
        overflow-y: hidden;
    }

    .read-error {
        position: absolute;
        top: 0;
        right: 0;
        left: 0;
        padding: var(--spacing-sm);
        color: var(--color-text-primary);
        background: var(--color-bg-secondary);
        font-family: var(--font-system), sans-serif;
    }
</style>
