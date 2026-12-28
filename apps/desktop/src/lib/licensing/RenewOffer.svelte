<script lang="ts">
    /** How the license gets new versions again: a link to renew it, or whose job that is. */
    import { openExternalUrl } from '#lib/tauri-commands/index.js'
    import LinkButton from '#lib/ui/LinkButton.svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { RENEW_URL } from './renew-url'

    interface Props {
        /** The organization manages the license, so the person can't renew it. */
        managed: boolean
        /** When not, what renewing brings first is this very version. */
        coversRunningVersion: boolean
    }

    const { managed, coversRunningVersion }: Props = $props()

    function handleRenew(event: MouseEvent) {
        event.preventDefault()
        void openExternalUrl(RENEW_URL)
    }
</script>

{#snippet renew(children: import('svelte').Snippet)}
    <LinkButton href={RENEW_URL} onclick={handleRenew}>{@render children()}</LinkButton>
{/snippet}

<p>
    {#if managed}
        {tString('licensing.updates.managedRenew')}
    {:else}
        <Trans
            key={coversRunningVersion ? 'licensing.updates.renewOffer' : 'licensing.updates.renewOfferNotCovered'}
            snippets={{ renew }}
        />
    {/if}
</p>

<style>
    p {
        margin: 0;
    }
</style>
