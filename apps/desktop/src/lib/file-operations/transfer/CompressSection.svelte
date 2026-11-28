<script lang="ts">
    /**
     * The Compress mode's own controls, in order: format (zip / 7z), the live size
     * estimate (zip only: it models deflate), the level, and "Protect with a
     * password". `TransferDialog` owns the state (`CompressOptions`), the path box
     * a format change rewrites, and every confirm gate; this only lays them out.
     */
    import ToggleGroup from '#lib/ui/ToggleGroup.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import CompressEstimateLine from './CompressEstimateLine.svelte'
    import CompressLevelControl from './CompressLevelControl.svelte'
    import CompressEncryptionControl from './CompressEncryptionControl.svelte'
    import { COMPRESS_FORMAT_OPTIONS, LOCKED_COMPRESS_FORMAT_OPTIONS } from './compress-format'
    import type { CompressOptions } from './compress-options.svelte'
    import type { CompressedSizeEstimate } from '#lib/tauri-commands/index.js'

    interface Props {
        compress: CompressOptions
        /** A confirm is on its way: the format and the password are settled. */
        locked: boolean
        estimate: CompressedSizeEstimate | null
        isScanning: boolean
        sourceIsLocal: boolean
        onFormatChange: (format: string) => void
        /** Enter in a password field presses the dialog's confirm. */
        onSubmit: () => void
    }

    const { compress, locked, estimate, isScanning, sourceIsLocal, onFormatChange, onSubmit }: Props = $props()
</script>

<div class="format-row">
    <span class="format-label" aria-hidden="true">{tString('fileOperations.transferDialog.compressFormatLabel')}</span>
    <ToggleGroup
        semantics="toggles"
        value={compress.format}
        options={locked ? LOCKED_COMPRESS_FORMAT_OPTIONS : COMPRESS_FORMAT_OPTIONS}
        onChange={onFormatChange}
        ariaLabel={tString('fileOperations.transferDialog.compressFormatLabel')}
    />
</div>
{#if compress.format === 'zip'}
    <CompressEstimateLine {estimate} {isScanning} {sourceIsLocal} />
{/if}
<CompressLevelControl />
<CompressEncryptionControl
    bind:enabled={compress.protect}
    bind:password={compress.password}
    bind:confirm={compress.confirm}
    bind:encryptFilenames={compress.encryptFilenames}
    bind:revealed={compress.revealed}
    format={compress.format}
    disabled={locked}
    {onSubmit}
/>

<style>
    /* A compact segmented control at its natural width, labelled on its left: the
       column it sits in would otherwise stretch the group's frame across the row. */
    .format-row {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
    }

    /* The same weight as the level's title below it, so the two read as one set. */
    .format-label {
        font-weight: 500;
        color: var(--color-text-primary);
    }
</style>
