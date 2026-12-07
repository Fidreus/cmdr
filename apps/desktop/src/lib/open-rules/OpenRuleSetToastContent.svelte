<script lang="ts">
    /**
     * The toast after the context menu's "Cmdr rule for .ext files" (or its "Stop"): what Cmdr
     * saved, and a way to the rules in Settings.
     */
    import { dismissToast } from '#lib/ui/toast/index.js'
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { openSettingsToOpenRules } from './open-rules-settings-link'

    interface Props {
        toastId: string
        message: string
    }

    const { toastId, message }: Props = $props()

    async function handleSettings(): Promise<void> {
        dismissToast(toastId)
        await openSettingsToOpenRules('open-rules-menu-toast')
    }
</script>

<div class="content">
    <span class="message">{message}</span>
    <ToastActions>
        <Button size="mini" variant="secondary" onclick={() => void handleSettings()}
            >{tString('fileExplorer.open.ruleSet.settings')}</Button
        >
    </ToastActions>
</div>

<style>
    .message {
        color: var(--color-text-primary);
    }
</style>
