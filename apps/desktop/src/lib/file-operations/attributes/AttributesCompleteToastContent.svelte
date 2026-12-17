<script lang="ts">
    /**
     * The toast after a Change attributes run: what changed and why anything stayed, plus Undo,
     * which puts every changed item's prior attributes back (`attributes-undo.ts`). Undo shows
     * only when the operation log recorded the run.
     */
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { dismissToast } from '#lib/ui/toast/index.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { runAttributesUndo } from './attributes-undo'

    interface Props {
        /** Dedup id of this toast, so Undo takes it down. */
        toastId: string
        /** The composed outcome (`attributesOutcome`), already localized. */
        message: string
        /** The journaled operation Undo reverses. */
        operationId: string
        /** Whether the operation log recorded the run; off, there's nothing to undo from. */
        undoable: boolean
    }

    const { toastId, message, operationId, undoable }: Props = $props()

    function handleUndo() {
        dismissToast(toastId)
        void runAttributesUndo(operationId)
    }
</script>

<div>
    <span class="message">{message}</span>
    {#if undoable}
        <ToastActions>
            <Button size="mini" variant="primary" onclick={handleUndo}>
                {tString('fileOperations.attributes.undoAction')}
            </Button>
        </ToastActions>
    {/if}
</div>

<style>
    .message {
        color: var(--color-text-primary);
    }
</style>
