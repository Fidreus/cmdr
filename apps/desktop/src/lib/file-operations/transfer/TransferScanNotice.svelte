<script lang="ts">
    /**
     * The setup dialog's word on a size scan that couldn't finish. Said plainly, because the
     * tallies above are then a floor rather than a total, and a dialog that goes quiet here is one
     * the user reads as "nothing to copy". The transfer can still start: the operation counts as it
     * goes, and the scan preview only feeds the Size line and a cache it can rebuild.
     */
    import Button from '#lib/ui/Button.svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'

    interface Props {
        /**
         * The preview refused before walking anything: no volume answers for the source (a phone
         * unplugged under a search-results pane). No Retry and no Confirm, since neither can work
         * until it's back.
         */
        sourceGone: boolean
        failure: { timedOut: boolean } | null
        onRetry: () => void
    }

    const { sourceGone, failure, onRetry }: Props = $props()
</script>

{#if sourceGone || failure}
    <p class="scan-unavailable type-small" role="status">
        <span class="scan-unavailable-icon" aria-hidden="true">
            <Icon name="triangle-alert" size={16} />
        </span>
        {#if sourceGone}
            <span>{tString('fileOperations.transferDialog.sourceNoLongerConnected')}</span>
        {:else if failure}
            <span>
                {failure.timedOut
                    ? tString('fileOperations.transferDialog.scanUnresponsive')
                    : tString('fileOperations.transferDialog.scanStopped')}
            </span>
            <Button variant="secondary" size="mini" onclick={onRetry}>
                {tString('fileOperations.transferDialog.scanRetry')}
            </Button>
        {/if}
    </p>
{/if}

<style>
    /* "Couldn't count": one row, warning-toned text on the dialog's own background
       (a caveat about the number above it, not a card of its own). */
    .scan-unavailable {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        margin: 0;
        color: var(--color-warning-text);
    }

    .scan-unavailable-icon {
        display: inline-flex;
        flex: 0 0 auto;
        color: var(--color-warning-text);
    }
</style>
