<script lang="ts">
    /**
     * The compare window's status bar: the totals ("3 changes · +12 · −4"), or "The files are
     * identical", and, once the person has stepped through the changes, which one they're on.
     * Presentational; the pane announces navigation through its `LiveAnnouncer`.
     */
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { CompareLayout } from '#lib/tauri-commands/index.js'

    interface Props {
        layout: CompareLayout
        /** 1-based change the person is on, or `null` while it isn't known (they scrolled by hand). */
        currentChange: number | null
    }

    const { layout, currentChange }: Props = $props()
</script>

<div class="compare-status-bar">
    {#if layout.identical}
        <span>{tString('compare.text.status.identical')}</span>
    {:else}
        <span
            >{tString('compare.text.status.summary', {
                changes: layout.changes,
                added: layout.addedLines,
                removed: layout.removedLines,
            })}</span
        >
        {#if currentChange !== null}
            <span class="position"
                >{tString('compare.text.status.position', { index: currentChange, total: layout.changes })}</span
            >
        {/if}
    {/if}
</div>

<style>
    .compare-status-bar {
        display: flex;
        flex-shrink: 0;
        gap: var(--spacing-md);
        padding: var(--spacing-xs) var(--spacing-sm);
        background: var(--color-bg-secondary);
        border-top: 1px solid var(--color-border-strong);
        color: var(--color-text-secondary);
        font-size: var(--font-size-sm);
    }

    .position {
        margin-left: auto;
        font-variant-numeric: tabular-nums;
    }
</style>
