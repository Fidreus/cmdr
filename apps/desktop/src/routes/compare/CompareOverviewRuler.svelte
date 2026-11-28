<script lang="ts">
    /**
     * The strip beside the scrollbar: the whole file squeezed into the window's height, each
     * bucket tinted by the strongest change in its slice of rows (`layout.ruler`, at most 512),
     * with a thumb for what's on screen. A click scrolls to that fraction of the file.
     *
     * A pointer aid only, so `aria-hidden`: the keyboard and screen reader reach every change
     * through the next / previous change commands, which announce where they land.
     */
    import type { CompareLayout } from '#lib/tauri-commands/index.js'
    import { bucketFraction, rowForFraction } from './compare-text'

    interface Props {
        layout: CompareLayout
        /** First visible row and how many fit, for the thumb. */
        topRow: number
        viewportRows: number
        /** Scrolls the view so `row` is on screen. */
        onJump: (row: number) => void
    }

    const { layout, topRow, viewportRows, onJump }: Props = $props()

    let strip: HTMLDivElement

    const buckets = $derived(
        layout.ruler.flatMap((kind, index) => (kind === null || kind === 'equal' || kind === 'fold' ? [] : [{ kind, index }])),
    )
    const bucketCount = $derived(layout.ruler.length)
    const thumbTop = $derived(layout.totalRows > 0 ? (topRow / layout.totalRows) * 100 : 0)
    const thumbHeight = $derived(layout.totalRows > 0 ? Math.max(2, (viewportRows / layout.totalRows) * 100) : 100)

    function handleClick(e: MouseEvent): void {
        const bounds = strip.getBoundingClientRect()
        if (bounds.height === 0) return
        onJump(rowForFraction((e.clientY - bounds.top) / bounds.height, layout.totalRows))
    }
</script>

<!-- A pointer shortcut only (hidden from assistive tech); the next / previous change commands are the keyboard route to every change. -->
<div class="ruler" aria-hidden="true" bind:this={strip} onclick={handleClick} data-compare-ruler>
    {#each buckets as bucket (bucket.index)}
        <div
            class="bucket {bucket.kind}"
            style="top: {bucketFraction(bucket.index, bucketCount) * 100}%; height: {100 / bucketCount}%"
        ></div>
    {/each}
    <div class="thumb" style="top: {thumbTop}%; height: {thumbHeight}%"></div>
</div>

<style>
    .ruler {
        position: relative;
        flex-shrink: 0;
        width: calc(12px * var(--font-scale));
        background: var(--color-bg-secondary);
        border-left: 1px solid var(--color-border-subtle);
    }

    .bucket {
        position: absolute;
        right: 0;
        left: 0;
        /* A change is at least a pixel tall however many buckets share the strip. */
        min-height: 2px;
    }

    .bucket.added {
        background: var(--color-diff-added-inline-bg);
    }

    .bucket.removed {
        background: var(--color-diff-removed-inline-bg);
    }

    /* A changed row has both sides, so the mark has both colors. */
    .bucket.changed {
        background: linear-gradient(
            90deg,
            var(--color-diff-removed-inline-bg) 50%,
            var(--color-diff-added-inline-bg) 50%
        );
    }

    .thumb {
        position: absolute;
        right: 0;
        left: 0;
        border: 1px solid var(--color-border-strong);
        background: color-mix(in srgb, var(--color-text-primary), transparent 90%);
        pointer-events: none;
    }
</style>
