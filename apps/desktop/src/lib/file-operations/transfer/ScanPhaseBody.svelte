<script lang="ts">
    import Size from '#lib/ui/Size.svelte'
    import Spinner from '#lib/ui/Spinner.svelte'
    import ProgressBar from '#lib/ui/ProgressBar.svelte'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { formatNumber } from '#lib/file-explorer/selection/selection-info-utils.js'
    import { formatDuration, formatFilesPerSecond, seconds } from '#lib/units/index.js'
    import { scanProgress } from '../scan-progress'
    import { useShortenMiddle } from '#lib/utils/shorten-middle-action.js'
    import Trans from '#lib/intl/Trans.svelte'
    import { t, tString } from '#lib/intl/messages.svelte.js'
    import type { TransferWaitLine } from './transfer-stall'

    interface Props {
        /** `comfortable` is the progress dialog's centred block; `compact` is
         *  the queue row's single line. Two densities, one layout — the same
         *  split `TransferProgressReadout` makes, and for the same reason: a
         *  scanning operation must look the same wherever it's watched. Compact
         *  drops the "From:" line and the current dir/file boxes, which the row
         *  already says or has no height for. */
        density?: 'comfortable' | 'compact'
        sourceFolderPath: string
        scanFilesFound: number
        scanDirsFound: number
        scanBytesFound: number
        scanFilesPerSec: number | null
        scanBytesPerSec: number | null
        scanCurrentDir: string | null
        currentFile: string | null
        /** The walk is parked on a pause. The spinner is a claim that it's
         *  moving, so it goes away; the tallies stay, because they're what it
         *  found before it stopped. */
        paused?: boolean
        /** The same wait line the progress readout shows (`waitLineFor`). Only
         *  a volume that went away has anything to say during a scan: an
         *  operation can wait for one before its first step (a Retry while the
         *  NAS is still down), and that wait happens while it still counts. */
        waitLine?: TransferWaitLine | null
        /** How many files the walk will find, when that's KNOWN (`scanFileTotal`):
         *  the bar and the time left show only then, ❌ never against a guess. */
        fileTotal?: number | null
    }

    const {
        density = 'comfortable',
        sourceFolderPath,
        scanFilesFound,
        scanDirsFound,
        scanBytesFound,
        scanFilesPerSec,
        scanBytesPerSec,
        scanCurrentDir,
        currentFile,
        paused = false,
        waitLine = null,
        fileTotal = null,
    }: Props = $props()

    const isCompact = $derived(density === 'compact')

    /** The walk's speed, through the one files-per-second policy the transfer
     *  bars use, so a slow scan reads "0.4 files/s" instead of the "0 files/s" a
     *  bare `Math.round` produced. `null` once it rounds to nothing, which is
     *  also what hides the whole line. */
    const scanRate = $derived(scanFilesPerSec === null ? null : formatFilesPerSecond(scanFilesPerSec))

    /** The volume the operation waits on to come back, when it does. The
     *  spinner goes with it, like a pause's: nothing is being counted. */
    const reconnectingTo = $derived(waitLine?.kind === 'reconnecting' ? waitLine.volumeName : null)

    /** The bar and the time left, both only with a known total. The ETA goes
     *  wherever the rate does (a pause or a person's wait drops the rate). */
    const progress = $derived(
        scanProgress({ filesFound: scanFilesFound, total: fileTotal, filesPerSecond: scanFilesPerSec }),
    )
    const etaText = $derived(
        progress.etaSeconds === null || paused || reconnectingTo !== null
            ? null
            : tString('fileOperations.transferProgress.etaRemaining', {
                  duration: formatDuration(seconds(progress.etaSeconds)),
              }),
    )
    const valueText = $derived(
        fileTotal === null
            ? undefined
            : tString('fileOperations.transferProgress.fileProgressValueText', {
                  doneText: formatNumber(scanFilesFound),
                  totalText: formatNumber(fileTotal),
                  count: fileTotal,
              }),
    )
</script>

<!-- Source path -->
{#if !isCompact}
    <div class="source-path type-hint">
        <span class="source-path-label">{tString('fileOperations.scanPhase.fromLabel')}</span>
        <span class="source-path-value" use:useShortenMiddle={{ text: sourceFolderPath, preferBreakAt: '/' }}></span>
    </div>
{/if}

<!-- Running tallies -->
<div class="scan-wait-stats type-small" class:compact={isCompact}>
    <div class="scan-stat">
        <span class="scan-value"><Size bytes={scanBytesFound} /></span>
    </div>
    <span class="scan-divider">/</span>
    <div class="scan-stat">
        <span class="scan-value">{formatNumber(scanFilesFound)}</span>
        <span class="scan-label">{t('fileOperations.scanPhase.scanFile', { count: scanFilesFound })}</span>
    </div>
    <span class="scan-divider">/</span>
    <div class="scan-stat">
        <span class="scan-value">{formatNumber(scanDirsFound)}</span>
        <span class="scan-label">{t('fileOperations.scanPhase.scanDir', { count: scanDirsFound })}</span>
    </div>
    {#if !paused && reconnectingTo === null}
        <span
            class="scan-status"
            role="img"
            aria-label={tString('fileOperations.shared.scanningTooltip')}
            use:tooltip={{ text: tString('fileOperations.shared.scanningTooltip') }}
        >
            <Spinner size="sm" />
        </span>
    {/if}
</div>

<!-- Counting bar: only against a known total (index or a files-only pick).
     Small, under the tallies and the spinner, so it reads as the count's
     progress, not as the write already under way. -->
{#if progress.fraction !== null}
    <div class="scan-bar" class:compact={isCompact}>
        <ProgressBar
            value={progress.fraction}
            size="sm"
            animated={!paused && reconnectingTo === null}
            ariaLabel={tString('fileOperations.shared.scanningTooltip')}
            ariaValuetext={valueText}
        />
    </div>
{/if}

{#if reconnectingTo !== null}
    <div class="scan-waiting type-small-note" role="status">
        {tString('fileOperations.transferProgress.waitingForVolume', { volume: reconnectingTo })}
    </div>
{/if}

<!-- Throughput -->
{#if scanRate !== null}
    <div class="scan-throughput type-fine-print">
        <span class="scan-throughput-value"
            >{tString('fileOperations.shared.fileRate', {
                count: scanRate.value,
                rateText: scanRate.text,
            })}</span
        >
        {#if scanBytesPerSec !== null && scanBytesPerSec > 0}
            <span class="scan-throughput-sep" aria-hidden="true">·</span>
            <span class="scan-throughput-value"><Trans key="fileOperations.shared.byteRate" snippets={{ size }} /></span
            >
        {/if}
        {#if etaText !== null}
            <span class="scan-throughput-sep" aria-hidden="true">·</span>
            <span class="scan-throughput-value">{etaText}</span>
        {/if}
    </div>
{/if}

<!-- Current directory + filename -->
{#if scanCurrentDir && !isCompact}
    <div class="scan-current-dir type-fine-print" use:useShortenMiddle={{ text: scanCurrentDir, preferBreakAt: '/' }}></div>
{/if}
{#if currentFile && !isCompact}
    <div class="current-file type-hint" use:useShortenMiddle={{ text: currentFile, preferBreakAt: '/' }}></div>
{/if}

{#snippet size(children: import('svelte').Snippet)}<Size bytes={scanBytesPerSec ?? 0} />{@render children()}{/snippet}

<style>
    .source-path {
        display: flex;
        align-items: baseline;
        justify-content: center;
        gap: var(--spacing-xs);
        overflow: hidden;
    }

    .source-path-label {
        flex-shrink: 0;
    }

    .source-path-value {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        white-space: nowrap;
    }

    .scan-wait-stats {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: var(--spacing-sm);
    }

    /* The row has one line to spend, so the tallies sit left of the spinner
       rather than centred under a heading that isn't there. */
    .scan-wait-stats.compact {
        justify-content: flex-start;
        gap: var(--spacing-xs);
        font-size: var(--font-size-xs); /* allowed-typography: compact tally line, xs primary: no named style */
    }

    .scan-status {
        display: inline-flex;
        align-items: center;
    }

    /* Says what the count is waiting on; the readout's stalled line uses the
       same, slightly stronger, tone. */
    .scan-waiting {
        text-align: center;
    }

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

    .scan-throughput-value {
        font-variant-numeric: tabular-nums;
    }

    .scan-throughput-sep {
        opacity: 0.6;
    }

    .scan-current-dir {
        padding: var(--spacing-xs) var(--spacing-md);
        overflow: hidden;
        white-space: nowrap;
        background: var(--color-bg-tertiary);
        border-radius: var(--radius-sm);
    }

    .scan-stat {
        display: flex;
        align-items: baseline;
        gap: var(--spacing-xs);
    }

    .scan-value {
        font-variant-numeric: tabular-nums;
        font-weight: var(--font-weight-medium);
    }

    .scan-label {
        color: var(--color-text-tertiary);
    }

    .scan-divider {
        color: var(--color-text-tertiary);
    }

    /* Current file styles - shared with parent but scoped here for the snippet portion */
    .current-file {
        padding: var(--spacing-sm) var(--spacing-xl);
        overflow: hidden;
        white-space: nowrap;
        background: var(--color-bg-tertiary);
        margin: 0 var(--spacing-lg);
        border-radius: var(--radius-sm);
    }
</style>
