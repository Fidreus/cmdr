<script lang="ts">
    /**
     * Many server files on their way to their apps at once (Enter on a selection): how many are left,
     * and Cancel for all of them. `remote-edit-host.ts` raises it in place of a toast per file.
     */
    import { dismissToast } from '#lib/ui/toast/index.js'
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { formatInteger } from '#lib/intl/number-format.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { cancelOpening } from './remote-edit-actions'
    import { remoteEditState } from './remote-edit-state.svelte'

    interface Props {
        toastId: string
    }

    const { toastId }: Props = $props()

    const opening = $derived(remoteEditState.sessions.filter((edit) => edit.status.type === 'opening'))

    function cancelAll(): void {
        dismissToast(toastId)
        for (const { sessionId } of opening) void cancelOpening(sessionId)
    }
</script>

<div>
<span class="message"
    >{tString('remoteEdit.toast.openingMany', {
        count: opening.length,
        countText: formatInteger(opening.length),
    })}</span
>
<ToastActions>
    <Button size="mini" variant="secondary" onclick={cancelAll}>{tString('remoteEdit.action.cancelOpenings')}</Button>
</ToastActions>
</div>

<style>
    .message {
        color: var(--color-text-primary);
    }
</style>
