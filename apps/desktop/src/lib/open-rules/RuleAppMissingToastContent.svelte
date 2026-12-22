<script lang="ts">
    /**
     * The toast when a rule sends a file to an app that's gone: nothing opened, and
     * Cmdr says so instead of quietly using another app. Two ways on: open this one
     * file where it would have gone without the missing app, named on the button where
     * there's a name, or fix the rule in Settings.
     *
     * One body for all three of a rule's apps: the opener that raises it words the message
     * and passes the way on (`DETAILS.md` § "A rule whose app is gone").
     */
    import { dismissToast } from '#lib/ui/toast/index.js'
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { openSettingsToOpenRules } from './open-rules-settings-link'

    interface Props {
        toastId: string
        message: string
        /** The app `onOpenOtherwise` opens the file in, for the button; `null` words it nameless. */
        otherAppName: string | null
        /** Opens the file the way it would have gone without the missing app. */
        onOpenOtherwise: () => void
    }

    const { toastId, message, otherAppName, onOpenOtherwise }: Props = $props()

    const openLabel = $derived(
        otherAppName === null
            ? tString('fileExplorer.open.ruleAppMissing.openIgnoringRule')
            : tString('fileExplorer.open.ruleAppMissing.openInApp', { appName: otherAppName }),
    )

    function handleOpen(): void {
        dismissToast(toastId)
        onOpenOtherwise()
    }

    async function handleEditRules(): Promise<void> {
        dismissToast(toastId)
        await openSettingsToOpenRules('open-rules-toast')
    }
</script>

<div class="content">
    <span class="message">{message}</span>
    <ToastActions>
        <Button size="mini" variant="secondary" onclick={() => void handleEditRules()}
            >{tString('fileExplorer.open.ruleAppMissing.editRules')}</Button
        >
        <Button size="mini" variant="primary" onclick={handleOpen}>{openLabel}</Button>
    </ToastActions>
</div>

<style>
    .message {
        color: var(--color-text-primary);
    }
</style>
