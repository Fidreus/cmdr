<script lang="ts">
    /**
     * A server's file on its way to another app: how far the download is, and Cancel. It reads the
     * session live; `edit-toasts.ts` raises it once the download takes a moment and takes it down.
     */
    import { dismissToast } from '#lib/ui/toast/index.js'
    import Button from '#lib/ui/Button.svelte'
    import ProgressBar from '#lib/ui/ProgressBar.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { RemoteEdit } from '#lib/ipc/bindings.js'
    import { editStateWords, serverParams } from './edit-words'
    import { cancelOpening } from './remote-edit-actions'
    import { editById, serverNameOf } from './remote-edit-state.svelte'

    interface Props {
        toastId: string
        /** The file as it was when the toast went up, for the moment between its last list and the dismissal. */
        edit: RemoteEdit
    }

    const { toastId, edit }: Props = $props()

    const live = $derived(editById(edit.sessionId) ?? edit)
    const words = $derived(editStateWords(live, { serverName: serverNameOf(live), nowMs: 0 }))

    function cancel(): void {
        dismissToast(toastId)
        void cancelOpening(edit.sessionId)
    }
</script>

<div class="content">
    <span class="message"
        >{tString('remoteEdit.toast.opening', {
            fileName: live.fileName,
            ...serverParams(serverNameOf(live)),
        })}</span
    >
    {#if words.progress !== undefined}
        <div class="bar">
            <ProgressBar
                value={words.progress}
                size="sm"
                ariaLabel={tString('remoteEdit.row.downloadAria', { fileName: live.fileName })}
                ariaValuetext={words.text}
            />
        </div>
    {/if}
    <ToastActions>
        <Button size="mini" variant="secondary" onclick={cancel}>{tString('remoteEdit.action.cancelOpening')}</Button>
    </ToastActions>
</div>

<style>
    .message {
        color: var(--color-text-primary);
    }

    .bar {
        display: flex;
        margin-top: var(--spacing-sm);
    }
</style>
