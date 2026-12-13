<script lang="ts">
    /**
     * The scan's honest progress, under its running tallies: always the rate,
     * plus a small counting bar and the time left when the file total is KNOWN
     * (`scan-progress.ts`). One component for every surface that watches a
     * scan (the progress dialog, a queue row, both setup dialogs), so none of
     * them can draw a bar against a guess.
     */
    import Size from '#lib/ui/Size.svelte'
    import ProgressBar from '#lib/ui/ProgressBar.svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatNumber } from '#lib/file-explorer/selection/selection-info-utils.js'
    import { formatDuration, formatFilesPerSecond, seconds } from '#lib/units/index.js'
    import { scanProgress } from './scan-progress'

    interface Props {
        filesFound: number
        /** `ScanThroughput`'s rate; `null` until it has two samples, and while
         *  the walk stands still. */
        filesPerSecond: number | null
        bytesPerSecond: number | null
        /** How many files the walk will find, when that's KNOWN (`scanFileTotal`):
         *  the bar and the time left show only then, ❌ never against a guess. */
        fileTotal: number | null
        /** The walk is counting: not paused, not waiting for a volume. A stopped
         *  walk keeps its bar, still, and loses its time left. */
        moving?: boolean
        /** The queue row's one line: no side padding on the bar. */
        compact?: boolean
        /** Where the rate line sits: centred under the progress dialog's
         *  tallies, flush right in the delete dialog's. */
        align?: 'center' | 'end'
    }

    const {
        filesFound,
        filesPerSecond,
        bytesPerSecond,
        fileTotal,
        moving = true,
        compact = false,
        align = 'center',
    }: Props = $props()

    /** Through the one files-per-second policy the transfer bars use, so a slow
     *  scan reads "0.4 files/s" instead of "0 files/s". `null` hides the line. */
    const rate = $derived(filesPerSecond === null ? null : formatFilesPerSecond(filesPerSecond))
    const progress = $derived(scanProgress({ filesFound, total: fileTotal, filesPerSecond }))
    const etaText = $derived(
        progress.etaSeconds === null || !moving
            ? null
            : tString('fileOperations.transferProgress.etaRemaining', {
                  duration: formatDuration(seconds(progress.etaSeconds)),
              }),
    )
    const valueText = $derived(
        fileTotal === null
            ? undefined
            : tString('fileOperations.transferProgress.fileProgressValueText', {
                  doneText: formatNumber(filesFound),
                  totalText: formatNumber(fileTotal),
                  count: fileTotal,
              }),
    )
</script>

<!-- Small, under the tallies and their spinner, so it reads as the count's
     progress and not as the write already under way. -->
{#if progress.fraction !== null}
    <div class="scan-bar" class:compact>
        <ProgressBar
            value={progress.fraction}
            size="sm"
            animated={moving}
            ariaLabel={tString('fileOperations.shared.scanningTooltip')}
            ariaValuetext={valueText}
        />
    </div>
{/if}

{#if rate !== null}
    <div class="scan-throughput type-fine-print" class:end={align === 'end'}>
        <span class="scan-throughput-value"
            >{tString('fileOperations.shared.fileRate', { count: rate.value, rateText: rate.text })}</span
        >
        {#if bytesPerSecond !== null && bytesPerSecond > 0}
            <span class="scan-throughput-sep" aria-hidden="true">·</span>
            <span class="scan-throughput-value"><Trans key="fileOperations.shared.byteRate" snippets={{ size }} /></span>
        {/if}
        {#if etaText !== null}
            <span class="scan-throughput-sep" aria-hidden="true">·</span>
            <span class="scan-throughput-value">{etaText}</span>
        {/if}
    </div>
{/if}

{#snippet size(children: import('svelte').Snippet)}<Size bytes={bytesPerSecond ?? 0} />{@render children()}{/snippet}

<style>
    .scan-bar {
        display: flex;
        padding: 0 var(--spacing-xl);
    }

    .scan-bar.compact {
        padding: 0;
    }

    .scan-throughput {
        display: flex;
        justify-content: center;
        gap: var(--spacing-xs);
    }

    .scan-throughput.end {
        justify-content: flex-end;
    }

    .scan-throughput-value {
        font-variant-numeric: tabular-nums;
    }

    .scan-throughput-sep {
        opacity: 0.6;
    }
</style>
