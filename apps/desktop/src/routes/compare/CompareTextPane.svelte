<script lang="ts">
    /**
     * The text-compare half of the compare window: toolbar, the aligned diff, the overview ruler,
     * and the status bar. The window shell (`+page.svelte`) opens the session and mounts this with
     * the result; everything after that is here.
     *
     * Owns the `CompareView`. A toggle or a fold expansion calls `compare_set_view`, which
     * re-lays out in Rust, and the answer (a new `CompareLayout`) bumps `layoutVersion` so the
     * view refetches rows. Stale answers (a second toggle before the first came back) are dropped.
     *
     * The change cursor (`cursorChange`) is the count of changes stepped past, so "Change 3 of 12"
     * is only said while it's KNOWN: scrolling by hand, or a re-layout away from the top, makes it
     * `null`, and the announcement then names the lines without a number rather than a wrong one.
     */
    import { tString } from '#lib/intl/messages.svelte.js'
    import { getAppLogger } from '#lib/logging/logger.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import LiveAnnouncer from '#lib/ui/LiveAnnouncer.svelte'
    import {
        compareFindChange,
        compareSetView,
        DEFAULT_COMPARE_VIEW,
        type CompareFileInfo,
        type CompareLayout,
        type CompareOpenResult,
        type CompareView,
    } from '#lib/tauri-commands/index.js'
    import CompareOverviewRuler from './CompareOverviewRuler.svelte'
    import CompareStatusBar from './CompareStatusBar.svelte'
    import CompareTextView from './CompareTextView.svelte'
    import CompareToolbar, { type CompareViewOption } from './CompareToolbar.svelte'
    import { compareKeyAction } from './compare-keyboard'
    import { encodingLabel } from './compare-text'
    import type { CompareTextViewApi } from './compare-text-view-api'

    interface Props {
        result: CompareOpenResult
    }

    const { result }: Props = $props()

    const log = getAppLogger('compare')

    let view = $state<CompareView>({ ...DEFAULT_COMPARE_VIEW })
    let layout = $state<CompareLayout | null>(result.layout)
    let layoutVersion = $state(0)
    let topRow = $state(0)
    let viewportRows = $state(1)
    /** 0 = at the top, before the first change; `null` = unknown (see the header). */
    let cursorChange = $state<number | null>(0)
    /** The top row the last change jump landed on; a different top row means the person scrolled. */
    let navTopRow: number | null = null
    /** The row the last jump went to, the next jump's starting point. */
    let cursorRow: number | null = null
    /** Orders `compare_set_view` calls, so only the newest answer is applied. */
    let viewRequest = 0
    let textView = $state<CompareTextViewApi | undefined>()
    let announcer = $state<{ announce: (message: string) => void } | undefined>()

    async function applyView(next: CompareView): Promise<void> {
        const previous = view
        const request = ++viewRequest
        view = next
        try {
            const nextLayout = await compareSetView(result.sessionId, next)
            if (request !== viewRequest) return
            layout = nextLayout
            layoutVersion++
            cursorChange = topRow === 0 ? 0 : null
            cursorRow = null
        } catch (error) {
            if (request !== viewRequest) return
            log.warn('compare_set_view failed: {error}', { error })
            view = previous
        }
    }

    function handleToggle(option: CompareViewOption, on: boolean): void {
        // A fold's id is the first left line it hides, so an ignore switch, which re-diffs, can make an
        // old id name a different fold. "Show all lines" keeps the diff, and with it the expansions.
        const expandedFolds = option === 'showAll' ? view.expandedFolds : []
        void applyView({ ...view, [option]: on, expandedFolds })
    }

    function handleExpandFold(foldId: number): void {
        if (view.expandedFolds.includes(foldId)) return
        void applyView({ ...view, expandedFolds: [...view.expandedFolds, foldId] })
    }

    function handleViewport(viewport: { topRow: number; viewportRows: number }): void {
        topRow = viewport.topRow
        viewportRows = viewport.viewportRows
        const atTop = cursorChange === 0 && viewport.topRow === 0
        if (cursorChange !== null && !atTop && viewport.topRow !== navTopRow) {
            cursorChange = null
            cursorRow = null
        }
    }

    /** Scrolls to a change, remembering where that put the top so a hand scroll can be told from it. */
    function jumpToChange(row: number): void {
        navTopRow = textView?.scrollToRow(row) ?? null
    }

    /** A click on the ruler is a hand scroll: the change count no longer says where the person is. */
    function jumpFromRuler(row: number): void {
        navTopRow = null
        textView?.scrollToRow(row)
    }

    /** The row of the change `forward` of the cursor, or `null` at the edge (or when the lookup failed). */
    async function findChangeRow(forward: boolean): Promise<number | null> {
        try {
            // At the very top the first change may BE row 0, which "next from row 0" would step past.
            if (forward && cursorChange === 0 && (await textView?.startsWithChange())) return 0
            return await compareFindChange(result.sessionId, cursorRow ?? topRow, forward)
        } catch (error) {
            log.warn('compare_find_change failed: {error}', { error })
            return null
        }
    }

    async function goToChange(forward: boolean): Promise<void> {
        if (!layout || layout.changes === 0) return
        const total = layout.changes
        const target = await findChangeRow(forward)
        if (target === null) {
            announcer?.announce(tString('compare.text.announce.noMoreChanges'))
            return
        }
        cursorRow = target
        if (cursorChange !== null) cursorChange = Math.max(1, Math.min(total, cursorChange + (forward ? 1 : -1)))
        jumpToChange(target)
        const span = await textView?.changeLines(target)
        if (!span) return
        announcer?.announce(
            tString('compare.text.announce.change', {
                known: cursorChange === null ? 'no' : 'yes',
                index: cursorChange ?? 0,
                total,
                lineCount: span.to - span.from + 1,
                from: span.from,
                to: span.to,
            }),
        )
    }

    function handleKeyDown(e: KeyboardEvent): void {
        const action = compareKeyAction(e)
        if (action === null) return
        e.preventDefault()
        void goToChange(action === 'nextChange')
    }
</script>

{#snippet fileHeader(side: string, info: CompareFileInfo)}
    <div class="file-header">
        <span class="sr-only">{side}</span>
        <span class="file-name" use:tooltip={{ text: info.fileName, overflowOnly: true }}>{info.fileName}</span>
        {#if info.encoding !== null}<span class="encoding">{encodingLabel(info.encoding)}</span>{/if}
    </div>
{/snippet}

<!-- The window's keys arrive from whichever control has focus, so the wrapper listens for them. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="compare-text-pane" onkeydown={handleKeyDown}>
    <CompareToolbar
        {view}
        hasChanges={(layout?.changes ?? 0) > 0}
        onToggle={handleToggle}
        onPrevChange={() => void goToChange(false)}
        onNextChange={() => void goToChange(true)}
    />
    {#if layout}
        <!-- Each name heads its own column, so which side is which never needs reading twice. -->
        <div class="file-headers">
            {@render fileHeader(tString('compare.text.side.left'), result.left)}
            {@render fileHeader(tString('compare.text.side.right'), result.right)}
        </div>
        <div class="body">
            <CompareTextView
                bind:this={textView}
                sessionId={result.sessionId}
                {layout}
                {layoutVersion}
                leftName={result.left.fileName}
                rightName={result.right.fileName}
                onExpandFold={handleExpandFold}
                onViewport={handleViewport}
            />
            <CompareOverviewRuler {layout} {topRow} {viewportRows} onJump={jumpFromRuler} />
        </div>
        <CompareStatusBar {layout} currentChange={cursorChange !== null && cursorChange > 0 ? cursorChange : null} />
    {/if}
    <LiveAnnouncer bind:this={announcer} />
</div>

<style>
    .compare-text-pane {
        display: flex;
        flex: 1;
        flex-direction: column;
        min-height: 0;
        background: var(--color-bg-primary);
        color: var(--color-text-primary);
    }

    .file-headers {
        display: grid;
        /* The two columns of the rows below, plus the overview ruler's width. */
        grid-template-columns: 1fr 1fr calc(12px * var(--font-scale));
        flex-shrink: 0;
        border-bottom: 1px solid var(--color-border-subtle);
        font-size: var(--font-size-sm);
    }

    .file-header {
        display: flex;
        align-items: baseline;
        gap: var(--spacing-xs);
        min-width: 0;
        padding: var(--spacing-xxs) var(--spacing-sm);
    }

    .file-header + .file-header {
        border-left: 1px solid var(--color-border-subtle);
    }

    .file-name {
        overflow: hidden;
        font-weight: 600;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .encoding {
        flex-shrink: 0;
        color: var(--color-text-secondary);
        font-size: var(--font-size-xs);
    }

    .body {
        display: flex;
        flex: 1;
        min-height: 0;
    }
</style>
