<script lang="ts">
    /**
     * A finished operation's buttons: Undo where the journal admits one, and Close, the default
     * button, so Return closes (it also holds focus where Return presses the focused button).
     */
    import Button from '#lib/ui/Button.svelte'
    import { enterPressesFocusedButton } from '#lib/ui/dialog-keys.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { createDoneUndo } from './transfer-done-undo.svelte'

    interface Props {
        doneUndo: Pick<ReturnType<typeof createDoneUndo>, 'state' | 'dispatching' | 'request'>
        onClose: () => void
    }

    const { doneUndo, onClose }: Props = $props()

    const undoState = $derived(doneUndo.state)
    /** Why Undo isn't pressable yet, or at all; nothing while it works. */
    const undoTooltip = $derived.by(() => {
        if (undoState.kind === 'waiting') return tString('fileOperations.transferProgress.undoWaitingTooltip')
        if (undoState.kind !== 'blocked') return undefined
        return tString(undoState.reason ?? 'fileOperations.transferProgress.undoUnavailableTooltip')
    })
</script>

<!-- An Undo that can't work yet (the journal row lands at `write-settled`) or at all is
     `aria-disabled` with the reason, ❌ never `disabled`, which would take the reason out of
     the tab order. -->
{#if undoState.kind !== 'none'}
    <Button
        variant="secondary"
        ariaDisabled={undoState.kind !== 'ready' || doneUndo.dispatching}
        tooltipContent={undoTooltip}
        onclick={doneUndo.request}>{tString('fileOperations.transferProgress.undo')}</Button
    >
{/if}
<Button variant="primary" isDefault autoFocus={enterPressesFocusedButton()} onclick={onClose}
    >{tString('fileOperations.transferProgress.close')}</Button
>
