<script lang="ts">
    /**
     * The toast when a rule sends a file to an app that's gone: nothing opened, and
     * Cmdr says so instead of quietly using another app. Two ways on: open this one
     * file in the OS's default app, named on the button where the OS has one, or fix
     * the rule in Settings.
     *
     * The open arrives as `onOpenIgnoringRule` so this body doesn't import the
     * opener that raises it (`file-explorer/pane/opening/default-app-open.ts`).
     */
    import { dismissToast } from '#lib/ui/toast/index.js'
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { openSettingsToOpenRules } from './open-rules-settings-link'

    interface Props {
        toastId: string
        message: string
        /** The app the OS opens this type in, for the button; `null` words it nameless. */
        defaultAppName: string | null
        /** Opens the file in the OS's default app, skipping the rules. */
        onOpenIgnoringRule: () => void
    }

    const { toastId, message, defaultAppName, onOpenIgnoringRule }: Props = $props()

    const openLabel = $derived(
        defaultAppName === null
            ? tString('fileExplorer.open.ruleAppMissing.openIgnoringRule')
            : tString('fileExplorer.open.ruleAppMissing.openInApp', { appName: defaultAppName }),
    )

    function handleOpen(): void {
        dismissToast(toastId)
        onOpenIgnoringRule()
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
