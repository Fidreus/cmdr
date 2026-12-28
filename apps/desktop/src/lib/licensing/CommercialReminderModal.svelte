<script lang="ts">
    import { markCommercialReminderDismissed, openExternalUrl } from '#lib/tauri-commands/index.js'
    import ModalDialog from '#lib/ui/ModalDialog.svelte'
    import Button from '#lib/ui/Button.svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { getCachedUpdateTerms } from './licensing-store.svelte'
    import RenewOffer from './RenewOffer.svelte'
    import { RENEW_URL } from './renew-url'

    interface Props {
        onClose: () => void
    }

    const { onClose }: Props = $props()

    async function handleDismiss() {
        await markCommercialReminderDismissed()
        onClose()
    }

    /** They have a commercial license, and run a version it doesn't cover: renewing is the way, not buying another. */
    const updateTerms = getCachedUpdateTerms()
    const renews = updateTerms !== null && !updateTerms.coversRunningVersion

    async function handleGetCommercial() {
        await openExternalUrl(renews ? RENEW_URL : 'https://getcmdr.com/pricing/')
    }
</script>

{#snippet lineBreak(children: import('svelte').Snippet)}<br />{@render children()}{/snippet}

<ModalDialog
    titleId="modal-title"
    blur
    dialogId="commercial-reminder"
    onclose={() => {
        void handleDismiss()
    }}
    containerStyle="max-width: 600px; background: var(--color-bg-primary); border-color: var(--color-border)"
>
    {#snippet title()}{tString('licensing.commercialReminder.title')}{/snippet}

    <div class="modal-body">
        {#if renews}
            <p class="message">{tString('licensing.updates.notCovered')}</p>
            <div class="info"><RenewOffer managed={false} /></div>
        {:else}
            <p class="message">{tString('licensing.commercialReminder.usingPersonal')}</p>
            <p class="message">{tString('licensing.commercialReminder.askCommercial')}</p>

            <p class="info">{tString('licensing.commercialReminder.priceInfo')}</p>
        {/if}

        <!-- eslint-disable-next-line cmdr/dialog-buttons-in-footer -- two equal-width choices (`flex: 1`), the decline one broken onto two lines on purpose (`declinePersonal`'s `<break/>`); the footer's right-aligned, never-wrapping row can't hold that shape -->
        <div class="actions">
            <Button variant="secondary" onclick={handleDismiss}>
                <Trans key="licensing.commercialReminder.declinePersonal" snippets={{ break: lineBreak }} />
            </Button>
            <Button variant="primary" onclick={handleGetCommercial}
                >{renews
                    ? tString('licensing.expiration.renew')
                    : tString('licensing.commercialReminder.getCommercial')}</Button
            >
        </div>
    </div>
</ModalDialog>

<style>
    .message {
        margin: 0 0 var(--spacing-sm);
        color: var(--color-text-secondary);
        line-height: var(--font-line-height-prose);
    }

    .info {
        margin: 0 0 var(--spacing-xl);
        color: var(--color-text-tertiary);
        line-height: var(--font-line-height-prose);
    }

    .actions {
        display: flex;
        gap: var(--spacing-md);
    }

    .actions :global(button) {
        flex: 1;
    }
</style>
