<script lang="ts">
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import FilterPopover from '#lib/ui/FilterPopover.svelte'
    import DemoAnchor from '../DemoAnchor.svelte'

    let anchorEl: HTMLButtonElement | undefined = $state()
    let open = $state(false)
</script>

<SectionCard id="components-filter-popover" label="Filter popover">
    <div class="cell">
        <p class="caption type-fine-print">
            The labelled-grid filter surface: a `Popover` with an uppercase section header. Used by the query dialogs'
            Size / Modified / Search-in popovers. Click the anchor to toggle.
        </p>
        <DemoAnchor
            bind:el={anchorEl}
            onclick={() => {
                open = !open
            }}
        >
            {open ? 'Close filter' : 'Open filter'}
        </DemoAnchor>
        {#if anchorEl}
            <FilterPopover
                anchor={anchorEl}
                {open}
                onClose={() => {
                    open = false
                }}
                label="Size"
                ariaLabel="Size filter options"
            >
                <div class="demo-grid" role="radiogroup" aria-label="Comparator">
                    <button type="button" class="demo-cell">any</button>
                    <button type="button" class="demo-cell is-selected">≥</button>
                    <button type="button" class="demo-cell">≤</button>
                </div>
            </FilterPopover>
        {/if}
    </div>
</SectionCard>

<style>
    .caption {
        margin: 0 0 var(--spacing-sm);
    }

    .demo-grid {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xxs);
    }

    .demo-cell {
        text-align: left;
        padding: var(--spacing-xxs) var(--spacing-sm);
        font-size: var(--font-size-sm); /* allowed-typography: dev gallery sample: not an app text style */
        background: transparent;
        border: 1px solid transparent;
        border-radius: var(--radius-sm);
        color: var(--color-text-primary); /* allowed-typography: dev gallery sample: not an app text style */
    }

    .demo-cell.is-selected {
        background: var(--color-accent-subtle);
        border-color: var(--color-accent);
    }
</style>
