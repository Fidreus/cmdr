<script lang="ts">
    /**
     * Some of the folders to delete may be links on their share, and nobody can tell which: the
     * person can go on, or connect directly first where that could get an answer.
     */
    import Button from '#lib/ui/Button.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import DeleteWarningBanner from './DeleteWarningBanner.svelte'
    import type { FriendlyErrorMessage } from '../transfer/transfer-error-messages'

    interface Props {
        text: FriendlyErrorMessage
        /** Absent where connecting can't get another answer; the button then stays away. */
        onConnect?: () => void
    }

    const { text, onConnect }: Props = $props()
</script>

<DeleteWarningBanner icon="link" dataTest="delete-hidden-links-warning">
    <div id="delete-hidden-links-text" class="hidden-links type-caption">
        <p><strong>{text.title}</strong></p>
        <p>
            <!-- eslint-disable-next-line svelte/no-at-html-tags -- Built by hiddenLinksMessage from the catalog, the share's name escaped; no other input. -->
            {@html text.message}
        </p>
        <p>{text.suggestion}</p>
        {#if onConnect}
            <Button variant="secondary" size="mini" onclick={onConnect}
                >{tString('fileOperations.errorDialog.connectDirectly')}</Button
            >
        {/if}
    </div>
</DeleteWarningBanner>

<style>
    .hidden-links {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: var(--spacing-xs);
        /* The button's own outline vanishes on the banner's tint. */
        --color-button-secondary-border: currentcolor;
        --color-button-secondary-border-top: currentcolor;
        --color-button-secondary-border-bottom: currentcolor;
    }
</style>
