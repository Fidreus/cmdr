<script lang="ts">
    /**
     * Before the original goes back over the server's file: a look at the server, the question, and,
     * when it can't be done, why. Presentational; `put-back.svelte.ts` runs it.
     *
     * No default button: a yes takes what the person saved off the server, and maybe somebody
     * else's change. Where Return presses the focused button (Windows, Linux), Cancel has the focus.
     */
    import ModalDialog from '#lib/ui/ModalDialog.svelte'
    import Button from '#lib/ui/Button.svelte'
    import Spinner from '#lib/ui/Spinner.svelte'
    import { enterPressesFocusedButton } from '#lib/ui/dialog-keys.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { PutBackCheck } from '#lib/ipc/bindings.js'
    import { putBackMayWorkLater, putBackRefusalWords } from './edit-words'
    import { placeKey } from './place-words'
    import type { PutBackFlow } from './remote-edit-state.svelte'

    interface Props {
        flow: PutBackFlow
        onConfirm: (check: PutBackCheck) => void
        onTryAgain: () => void
        onClose: () => void
    }

    const { flow, onConfirm, onTryAgain, onClose }: Props = $props()

    const phase = $derived(flow.phase)
    const isRefused = $derived(phase.type === 'refused')
    const check = $derived(phase.type === 'asking' ? phase.check : null)
</script>

<ModalDialog
    dialogId="remote-edit-put-back"
    titleId="remote-edit-put-back-title"
    ariaDescribedby="remote-edit-put-back-body"
    role="alertdialog"
    containerStyle="width: 440px; min-width: 360px"
    resizable="horizontal"
    onclose={onClose}
>
    {#snippet title()}{#if isRefused}{tString('remoteEdit.putBack.refusedTitle')}{:else if flow.fileName === null}{tString(
                'remoteEdit.putBack.titleUnnamed',
            )}{:else}{tString('remoteEdit.putBack.title', { fileName: flow.fileName })}{/if}{/snippet}

    <!-- A live region: the look at the server ends in new words under a title that stays. -->
    <div id="remote-edit-put-back-body" class="body type-description" aria-live="polite">
        {#if phase.type === 'checking' || phase.type === 'working'}
            <p class="busy">
                <Spinner size="sm" />
                <span>{tString(phase.type === 'checking' ? 'remoteEdit.putBack.checking' : 'remoteEdit.putBack.working')}</span>
            </p>
        {:else if phase.type === 'refused'}
            <p>{putBackRefusalWords(phase.why)}</p>
        {:else}
            <p>{tString(
                    placeKey(
                        phase.check.changed === null ? 'remoteEdit.putBack.body' : 'remoteEdit.putBack.bodyChanged',
                        phase.check.place,
                    ),
                )}</p>
            {#if phase.check.hasUnsent}
                <p>
                    {tString(
                        placeKey(
                            flow.target.type === 'session'
                                ? 'remoteEdit.putBack.unsentTrashed'
                                : 'remoteEdit.putBack.unsentKept',
                            phase.check.place,
                        ),
                    )}
                </p>
            {/if}
        {/if}
    </div>

    {#snippet footer()}
        <Button autoFocus={enterPressesFocusedButton()} onclick={onClose}
            >{tString(
                isRefused || phase.type === 'working' ? 'remoteEdit.putBack.close' : 'remoteEdit.putBack.cancel',
            )}</Button
        >
        {#if phase.type === 'refused'}
            {#if putBackMayWorkLater(phase.why)}
                <Button variant="primary" onclick={onTryAgain}>{tString('remoteEdit.action.tryAgain')}</Button>
            {/if}
        {:else if phase.type !== 'working'}
            <Button
                variant={check !== null && check.changed !== null ? 'danger' : 'primary'}
                disabled={check === null}
                onclick={() => {
                    if (check !== null) onConfirm(check)
                }}
                >{tString(
                    check !== null && check.changed !== null
                        ? 'remoteEdit.putBack.confirmChanged'
                        : 'remoteEdit.action.putBack',
                )}</Button
            >
        {/if}
    {/snippet}
</ModalDialog>

<style>
    .body {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
        min-height: 3em;
    }

    p {
        margin: 0;
    }

    .busy {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
    }
</style>
