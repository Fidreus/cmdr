<script lang="ts">
    /** How the Full Disk Access step came out, at the top of the AI step. */
    import type { Snippet } from 'svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { MessageKey } from '#lib/intl/keys.gen.js'

    interface Props {
        tone: 'ok' | 'info' | 'warn'
        icon: 'shield-check' | 'shield-off' | 'triangle-alert'
        titleKey: MessageKey
        /** The body, inside one paragraph. */
        children: Snippet
    }

    const { tone, icon, titleKey, children }: Props = $props()
</script>

<section
    class="banner"
    class:banner-ok={tone === 'ok'}
    class:banner-info={tone === 'info'}
    class:banner-warn={tone === 'warn'}
    role="status"
>
    <span class="banner-icon"><Icon name={icon} size={20} /></span>
    <div class="banner-body">
        <p class="type-panel-title">{tString(titleKey)}</p>
        <p>{@render children()}</p>
    </div>
</section>

<style>
    .banner {
        display: flex;
        align-items: flex-start;
        gap: var(--spacing-md);
        padding: var(--spacing-md) var(--spacing-lg);
        border-radius: var(--radius-md);
        border: 1px solid var(--color-border);
        background: var(--color-bg-tertiary);
    }

    .banner-ok {
        border-color: color-mix(in srgb, var(--color-allow), transparent 60%);
        background: color-mix(in srgb, var(--color-allow), transparent 92%);
    }

    .banner-info {
        border-color: var(--color-border);
        background: var(--color-bg-tertiary);
    }

    .banner-warn {
        border-color: color-mix(in srgb, var(--color-warning), transparent 60%);
        background: var(--color-warning-bg);
    }

    .banner-icon {
        display: inline-flex;
        flex-shrink: 0;
        align-items: center;
        justify-content: center;
        width: 24px;
        height: 24px;
        color: var(--color-text-secondary);
    }

    .banner-ok .banner-icon {
        color: var(--color-allow);
    }

    .banner-warn .banner-icon {
        color: var(--color-warning);
    }

    .banner-body {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
        min-width: 0;
    }

    .banner-body p {
        margin: 0;
        line-height: var(--font-line-height-prose);
    }
</style>
