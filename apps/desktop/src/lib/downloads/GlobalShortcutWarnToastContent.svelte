<script lang="ts">
    /**
     * First-trigger warn toast for the global go-to-latest hotkey (default ⌃⌥⌘J).
     *
     * Fires once per fresh binding (the `acknowledged` flag, reset whenever
     * the user rebinds, controls suppression). The toast itself is purely
     * informational — the bridge already flipped `acknowledged = true` BEFORE
     * opening this toast, so the buttons don't re-write that bit. "Turn it
     * off" additionally flips `enabled = false` and asks the backend to
     * unregister live.
     *
     * Props-only. We snapshot the binding string at toast-creation time so a
     * mid-flight remap doesn't mutate the visible copy — the toast describes
     * THIS one combo the user just pressed.
     */
    import { dismissToast } from '#lib/ui/toast/index.js'
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { setGlobalGoToLatestShortcut } from '#lib/tauri-commands/index.js'
    import { setGlobalGoToLatestEnabled } from './global-shortcut-setting'
    import { getAppLogger } from '#lib/logging/logger.js'
    import { tString } from '#lib/intl/messages.svelte.js'

    interface Props {
        toastId: string
        binding: string
    }

    const { toastId, binding }: Props = $props()
    const log = getAppLogger('downloads')

    function handleKeepOn(): void {
        // `acknowledged` was already flipped to true by the bridge before
        // this toast appeared. Just dismiss.
        dismissToast(toastId)
    }

    async function handleTurnOff(): Promise<void> {
        setGlobalGoToLatestEnabled(false)
        try {
            // Tell the backend to unregister live so the next ⌃⌥⌘J in Chrome
            // doesn't still fire. The Settings UI store change also drives
            // this, but the IPC ack here is what the test asserts on.
            const result = await setGlobalGoToLatestShortcut(false, binding)
            if (result.status === 'error') {
                log.warn('setGlobalGoToLatestShortcut(false, ...) returned an error: {error}', {
                    error: JSON.stringify(result.error),
                })
            }
        } catch (err) {
            log.warn('Failed to call setGlobalGoToLatestShortcut: {err}', { err })
        }
        dismissToast(toastId)
    }
</script>

<div class="content">
    <span class="message">{tString('downloads.warnToast.message', { binding })}</span>
    <ToastActions>
        <Button size="mini" variant="secondary" onclick={handleTurnOff}>{tString('downloads.warnToast.turnOff')}</Button>
        <Button size="mini" variant="primary" onclick={handleKeepOn}>{tString('downloads.warnToast.keepOn')}</Button>
    </ToastActions>
</div>

<style>
    .message {
        color: var(--color-text-primary);
    }
</style>
