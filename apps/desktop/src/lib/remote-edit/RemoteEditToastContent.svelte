<script lang="ts">
    /** A sentence about an edited file and what can be done about it. Every press closes the toast. */
    import { dismissToast } from '#lib/ui/toast/index.js'
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import type { EditToastAction } from './edit-toasts'

    interface Props {
        toastId: string
        message: string
        actions: EditToastAction[]
    }

    const { toastId, message, actions }: Props = $props()

    function press(action: EditToastAction): void {
        dismissToast(toastId)
        action.run()
    }
</script>

<div class="content">
    <span class="message">{message}</span>
    <ToastActions>
        {#each actions as action (action.label)}
            <Button
                size="mini"
                variant={action.primary === true ? 'primary' : 'secondary'}
                onclick={() => {
                    press(action)
                }}>{action.label}</Button
            >
        {/each}
    </ToastActions>
</div>

<style>
    .message {
        color: var(--color-text-primary);
    }
</style>
