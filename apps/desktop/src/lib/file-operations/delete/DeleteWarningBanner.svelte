<script lang="ts">
    /** The delete dialog's warning-colored strip: a glyph and what it's about. */
    import type { Snippet } from 'svelte'
    import Icon from '#lib/ui/Icon.svelte'

    interface Props {
        icon: 'triangle-alert' | 'link'
        dataTest?: string
        children: Snippet
    }

    const { icon, dataTest, children }: Props = $props()
</script>

<div class="warning-banner" role="alert" data-test={dataTest}>
    <span class="warning-icon" aria-hidden="true">
        <Icon name={icon} size={18} />
    </span>
    {@render children()}
</div>

<style>
    .warning-banner {
        display: flex;
        align-items: flex-start;
        gap: var(--spacing-sm);
        padding: var(--spacing-sm) var(--spacing-md);
        background: var(--color-warning-bg);
        border: 1px solid var(--color-warning);
        border-radius: var(--radius-md);
    }

    .warning-icon {
        flex-shrink: 0;
        color: var(--color-warning);
        margin-top: 1px;
    }

    .warning-banner :global(p) {
        margin: 0;
        /* The caption grey stays under 4.5:1 on this background in light mode. */
        color: var(--color-text-primary);
    }
</style>
