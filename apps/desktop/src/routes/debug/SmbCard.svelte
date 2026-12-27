<!-- A titled card of the SMB diagnostics panel: a grid of `SmbMetric`s, or its own content across the whole row. -->
<script lang="ts">
    import type { Snippet } from 'svelte'

    interface Props {
        title: string
        /** Spans the row, and `children` lay themselves out. */
        wide?: boolean
        children: Snippet
    }

    const { title, wide = false, children }: Props = $props()
</script>

<div class="smb-card" class:smb-card-wide={wide}>
    <div class="smb-card-title type-group-heading">{title}</div>
    {#if wide}
        {@render children()}
    {:else}
        <div class="smb-card-grid">{@render children()}</div>
    {/if}
</div>

<style>
    /* stylelint-disable declaration-property-value-disallowed-list -- Dev utility panel */

    .smb-card {
        background: var(--color-bg-secondary);
        border-radius: var(--radius-md);
        padding: 10px 12px;
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .smb-card-wide {
        grid-column: 1 / -1;
    }

    .smb-card-title {
        text-transform: uppercase;
        letter-spacing: 0.5px;
    }

    .smb-card-grid {
        display: grid;
        grid-template-columns: 1fr auto;
        gap: 3px 8px;
        font-size: var(--font-size-sm); /* allowed-typography: debug window panel: dense dev one-off */
        align-items: baseline;
    }
</style>
