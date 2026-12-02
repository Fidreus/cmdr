<script lang="ts">
    /**
     * The toast a job sent to the background leaves behind (setup-dialog F2, the
     * progress dialog's Background / Queue, an auto-queue): where it went, and the
     * one way to the queue window, which backgrounding never opens by itself. The
     * action dismisses the toast, as the failure notice's does: the window then
     * says it all.
     */
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { dismissToast } from '#lib/ui/toast/index.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { openQueueWindow } from '#lib/file-operations/queue/queue-window.js'

    interface Props {
        /** Dedup id of this toast; lets the action get out of its own way. */
        toastId: string
        /** The already-resolved sentence saying where the job went. */
        message: string
    }

    const { toastId, message }: Props = $props()

    function showQueue(): void {
        void openQueueWindow()
        dismissToast(toastId)
    }
</script>

<div class="toast-body">
    <span>{message}</span>
    <ToastActions>
        <Button size="mini" variant="secondary" onclick={showQueue}>{tString('queue.handoffToast.action')}</Button>
    </ToastActions>
</div>

<style>
    .toast-body {
        font-size: var(--font-size-sm); /* allowed-typography: toast body, sm primary: no named style */
    }
</style>
