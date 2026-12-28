<script lang="ts">
    /** The update's status in Settings: where it stands, or why it didn't finish, with a report where one helps. */
    import ReportOffer from '#lib/error-reporter/ReportOffer.svelte'
    import {
        describeUpdateFailure,
        formatUpdateStatus,
        updateFailureOffersReport,
        type UpdateStatusReadable,
    } from './update-status-text'

    interface Props {
        update: UpdateStatusReadable
    }

    const { update }: Props = $props()

    const statusText = $derived(formatUpdateStatus(update))
    const failureText = $derived(update.failure === null ? null : describeUpdateFailure(update.failure))
    const offersReport = $derived(update.failure !== null && updateFailureOffersReport(update.failure))
</script>

{#if failureText !== null}
    <span class="failure-message">{failureText}</span>
    {#if offersReport}
        <!-- The note is the sentence shown here; the raw detail is already in the log the report bundles. The
             Settings window doesn't host the dialog, so the main window opens it (`error-report-flow.svelte.ts`). -->
        <ReportOffer incident={{ kind: 'message', from: 'updateFailure', text: failureText }} look="link" />
    {/if}
{:else if statusText}
    <span class="status-text">{statusText}</span>
{/if}

<style>
    .failure-message {
        color: var(--color-text-primary);
    }
</style>
