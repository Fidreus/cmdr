<script lang="ts">
    /**
     * The setup dialog's running count: size, files, and folders, with the conflict check's
     * spinner tucked beside the files. `data-scan-state` is the race-free "counting done" marker
     * for E2E (`scanState` in `TransferDialog.svelte` says what each value means).
     */
    import type { Snippet } from 'svelte'
    import Size from '#lib/ui/Size.svelte'
    import Spinner from '#lib/ui/Spinner.svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { t, tString } from '#lib/intl/messages.svelte.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { formatNumber } from '#lib/file-explorer/selection/selection-info-utils.js'

    interface Props {
        scanState: 'counting' | 'done' | 'skipped' | 'unavailable'
        bytes: number
        /** Files the scan can't size (a single `.gz`): `bytes` is then only a floor. */
        unknownLengthFiles: number
        files: number
        folders: number
        isScanning: boolean
        isCheckingConflicts: boolean
    }

    const { scanState, bytes, unknownLengthFiles, files, folders, isScanning, isCheckingConflicts }: Props = $props()

    let showConflictSpinner = $state(false)
    $effect(() => {
        showConflictSpinner = false
        if (!isCheckingConflicts) return
        const timer = setTimeout(() => { showConflictSpinner = true; }, 100)
        return () => { clearTimeout(timer); }
    })
</script>

{#snippet knownSize(children: Snippet)}<Size {bytes} />{@render children()}{/snippet}

<div class="scan-stats type-small" data-scan-state={scanState}>
    <!-- A rename measures nothing, so it shows no size: "0 bytes" would be a number nobody measured. -->
    {#if scanState !== 'skipped'}
        <div class="scan-stat" data-stat="size">
            <span class="scan-value">
                {#if unknownLengthFiles > 0}<Trans
                        key="fileOperations.transferDialog.scanSizeFloor"
                        params={{ known: bytes > 0 ? 'yes' : 'no' }}
                        snippets={{ size: knownSize }}
                    />{:else}<Size {bytes} />{/if}
            </span>
        </div>
        <span class="scan-divider">/</span>
    {/if}
    <div class="scan-stat" data-stat="files">
        <span class="scan-value">{formatNumber(files)}</span>
        <span class="scan-label">{t('fileOperations.transferDialog.scanFile', { count: files })}</span>
        <span class="conflict-check-status">
            {#if isCheckingConflicts && showConflictSpinner}
                <span
                    class="conflict-check-spinner"
                    use:tooltip={{ text: tString('fileOperations.transferDialog.checkingConflicts') }}
                >
                    <Spinner size="sm" label={tString('fileOperations.transferDialog.checkingConflicts')} />
                </span>
            {/if}
        </span>
    </div>
    <span class="scan-divider">/</span>
    <div class="scan-stat" data-stat="folders">
        <span class="scan-value">{formatNumber(folders)}</span>
        <span class="scan-label">{t('fileOperations.transferDialog.scanDir', { count: folders })}</span>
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

    /* Reserve the indicator's width even when a check finishes before the delay. */
    .conflict-check-status {
        display: inline-flex;
        align-self: center;
        width: 12px;
        height: 12px;
        flex: 0 0 auto;
    }

    .conflict-check-spinner {
        display: inline-flex;
    }
</style>
