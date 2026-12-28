<script lang="ts">
    import Button from '#lib/ui/Button.svelte'
    import { getAppLogger } from '#lib/logging/logger.js'
    import { openSettingsWindow } from '#lib/settings/settings-window.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { dismissToast } from '#lib/ui/toast/index.js'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { updateState } from './update-state.svelte'
    import { describeUpdateFailure, formatUpdateStatus, updateFailureOffersReport } from './update-status-text'
    import ReportOffer from '#lib/error-reporter/ReportOffer.svelte'

    const statusText = $derived(formatUpdateStatus(updateState))
    const failureText = $derived(updateState.failure === null ? null : describeUpdateFailure(updateState.failure))
    const offersReport = $derived(updateState.failure !== null && updateFailureOffersReport(updateState.failure))
    const asksForChoice = $derived(updateState.failure === null && updateState.license?.reason === 'awaitingChoice')

    const log = getAppLogger('updater')

    async function openLicenseSettings() {
        try {
            await openSettingsWindow('update-check-toast', ['License'])
        } catch (error) {
            log.warn("Couldn't open the license settings: {error}", { error })
            return
        }
        dismissToast('update-check')
    }
</script>

<div class="content">
    {#if failureText !== null}
        <span class="message">{failureText}</span>
        {#if offersReport}
            <ToastActions>
                <!-- The note is the sentence the toast showed; the raw detail is already in the log the report bundles. -->
                <ReportOffer incident={{ kind: 'message', from: 'updateFailure', text: failureText }} size="mini" />
            </ToastActions>
        {/if}
    {:else}
        <span class="message">{statusText}</span>
        {#if asksForChoice}
            <ToastActions>
                <Button variant="primary" size="mini" onclick={() => void openLicenseSettings()}>
                    {tString('updates.toast.openLicenseSettings')}
                </Button>
            </ToastActions>
        {/if}
    {/if}
</div>
