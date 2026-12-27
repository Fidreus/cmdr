<script lang="ts">
    /**
     * Where this feature's dialogs and its live region render, mounted for good by
     * `routes/(main)/+layout.svelte`, after the page: the operation log raises the put-back question
     * over itself. What's open is `remote-edit-state.svelte.ts`'s; each dialog reads its file live.
     */
    import { onMount } from 'svelte'
    import LiveAnnouncer from '#lib/ui/LiveAnnouncer.svelte'
    import type { PutBackCheck, RemoteEditConflictAnswer } from '#lib/ipc/bindings.js'
    import { registerEditAnnouncer } from './announcer'
    import ConflictDialog from './ConflictDialog.svelte'
    import PutBackDialog from './PutBackDialog.svelte'
    import StopEditDialog from './StopEditDialog.svelte'
    import { answerConflict, closeEditDialog, compareVersions, stopEditing } from './remote-edit-actions'
    import { closePutBack, confirmPutBackNow, lookAgain } from './put-back.svelte'
    import { editById, remoteEditState } from './remote-edit-state.svelte'

    const dialog = $derived(remoteEditState.dialog)
    const edit = $derived(dialog === null ? undefined : editById(dialog.sessionId))

    let announcer = $state<{ announce: (message: string) => void }>()
    onMount(() => registerEditAnnouncer((message) => announcer?.announce(message)))
</script>

<LiveAnnouncer bind:this={announcer} />

{#if dialog?.kind === 'conflict' && edit?.status.type === 'conflict'}
    {@const { conflict, about, server } = edit.status}
    <ConflictDialog
        fileName={edit.fileName}
        place={edit.place}
        {about}
        {server}
        onAnswer={(answer: RemoteEditConflictAnswer) => void answerConflict(edit, conflict, answer)}
        onCompare={() => void compareVersions(edit.sessionId)}
        onLater={closeEditDialog}
    />
{:else if dialog?.kind === 'stop' && edit !== undefined}
    <StopEditDialog
        fileName={edit.fileName}
        place={edit.place}
        status={edit.status.type}
        onUpload={() => void stopEditing(edit, 'uploadFirst')}
        onTrash={() => void stopEditing(edit, 'trashEdit')}
        onResolve={() => {
            remoteEditState.dialog = { kind: 'conflict', sessionId: edit.sessionId }
        }}
        onKeep={closeEditDialog}
    />
{/if}

{#if remoteEditState.putBack !== null}
    <PutBackDialog
        flow={remoteEditState.putBack}
        onConfirm={(check: PutBackCheck) => void confirmPutBackNow(check)}
        onTryAgain={lookAgain}
        onClose={closePutBack}
    />
{/if}
