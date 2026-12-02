<script lang="ts">
    /**
     * The "Cloud AI is off" toast an AI search or selection raises when the AI mode is Cloud and
     * "Allow cloud AI" isn't on (the backend refused before sending anything). It carries the
     * way out: a button to the switch in Settings > AI > Provider. ❌ It never grants consent
     * itself; only the switch does (`AiCloudConsentToggle.svelte`).
     */
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { openCloudConsentSettings } from './cloud-consent.svelte'
</script>

<div class="content">
    <strong class="title type-small-heading">{tString('ai.translateError.noCloudConsent.title')}</strong>
    <span class="body">{tString('ai.translateError.noCloudConsent.body')}</span>
    <ToastActions>
        <Button size="mini" variant="secondary" onclick={() => { openCloudConsentSettings('ai-translate-toast'); }}>
            {tString('queryUi.ai.openSettings')}
        </Button>
    </ToastActions>
</div>

<style>
    .content {
        font-size: var(--font-size-sm); /* allowed-typography: sm primary regular body has no named style */
    }

    /* Its own line, while the root stays block flow so the body wraps around the toast's corner. */
    .title {
        display: block;
    }
</style>
