<script lang="ts">
    /**
     * A setup dialog's running count: size, files, and folders on one line, with a spinner while
     * the scan runs. `data-scan-state` is the race-free "counting done" marker for E2E; there's no
     * visual completion badge.
     */
    import type { Snippet } from 'svelte'
    import Spinner from '#lib/ui/Spinner.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { formatNumber } from '#lib/file-explorer/selection/selection-info-utils.js'

    interface Props {
        scanState: 'counting' | 'done' | 'skipped' | 'unavailable'
        /** The size as the dialog words it. Left out where nobody measured one. */
        size?: Snippet
        files: number
        fileLabel: string
        /** Right after the files. */
        besideFiles?: Snippet
        folders: number
        folderLabel: string
        isScanning: boolean
    }

    const { scanState, size, files, fileLabel, besideFiles, folders, folderLabel, isScanning }: Props = $props()
</script>

<div class="scan-stats type-small" data-scan-state={scanState}>
    {#if size}
        <div class="scan-stat" data-stat="size">
            <span class="scan-value">{@render size()}</span>
        </div>
        <span class="scan-divider">/</span>
    {/if}
    <div class="scan-stat" data-stat="files">
        <span class="scan-value">{formatNumber(files)}</span>
        <span class="scan-label">{fileLabel}</span>
        {@render besideFiles?.()}
    </div>
    <span class="scan-divider">/</span>
    <div class="scan-stat" data-stat="folders">
        <span class="scan-value">{formatNumber(folders)}</span>
        <span class="scan-label">{folderLabel}</span>
    </div>
    {#if isScanning}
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

<style>
    /* Right-aligned so the tallies sit under the dialog's right edge and don't
       compete with the left-aligned labels above them. */
    .scan-stats {
        display: flex;
        align-items: center;
        justify-content: flex-end;
        gap: var(--spacing-sm);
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

    .scan-status {
        display: inline-flex;
        align-items: center;
    }
</style>
