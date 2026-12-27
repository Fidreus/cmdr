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
    import { tString } from '#lib/intl/messages.svelte.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import ScanTallies from '../ScanTallies.svelte'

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

{#snippet size()}
    {#if unknownLengthFiles > 0}<Trans
            key="fileOperations.transferDialog.scanSizeFloor"
            params={{ known: bytes > 0 ? 'yes' : 'no' }}
            snippets={{ size: knownSize }}
        />{:else}<Size {bytes} />{/if}
{/snippet}

{#snippet conflictCheck()}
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
{/snippet}

<!-- A rename measures nothing, so it shows no size: "0 bytes" would be a number nobody measured. -->
<ScanTallies
    {scanState}
    size={scanState === 'skipped' ? undefined : size}
    {files}
    fileLabel={tString('fileOperations.transferDialog.scanFile', { count: files })}
    besideFiles={conflictCheck}
    {folders}
    folderLabel={tString('fileOperations.transferDialog.scanDir', { count: folders })}
    {isScanning}
/>

<style>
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
