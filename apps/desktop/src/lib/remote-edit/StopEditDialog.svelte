<script lang="ts">
    /**
     * Stopping a file whose newest save the server doesn't have. Presentational.
     *
     * Return uploads and stops, or goes on to the conflict's own question: neither loses anything,
     * and an upload never replaces a version nobody looked at.
     */
    import ModalDialog from '#lib/ui/ModalDialog.svelte'
    import Button from '#lib/ui/Button.svelte'
    import type { MessageKey } from '#lib/intl/keys.gen.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { placeKey } from './place-words'
    import type { RemoteEditPlace, RemoteEditStatus } from '#lib/ipc/bindings.js'

    interface Props {
        fileName: string
        place: RemoteEditPlace
        status: RemoteEditStatus['type']
        onUpload: () => void
        onTrash: () => void
        /** On to the conflict, for a file that has one. */
        onResolve: () => void
        onKeep: () => void
    }

    const { fileName, place, status, onUpload, onTrash, onResolve, onKeep }: Props = $props()

    const inConflict = $derived(status === 'conflict')

    const body = $derived.by((): MessageKey => {
        if (status === 'conflict') return 'remoteEdit.stop.bodyConflict'
        if (status === 'waiting') return 'remoteEdit.stop.bodyWaiting'
        if (status === 'unrecognized') return 'remoteEdit.stop.bodyUnrecognized'
        if (status === 'refused') return 'remoteEdit.stop.bodyRefused'
        return 'remoteEdit.stop.body'
    })
</script>

<ModalDialog
    dialogId="remote-edit-stop"
    titleId="remote-edit-stop-title"
    ariaDescribedby="remote-edit-stop-body"
    role="alertdialog"
    containerStyle="width: 480px; min-width: 360px"
    resizable="horizontal"
    onclose={onKeep}
>
    {#snippet title()}{tString(placeKey(inConflict ? 'remoteEdit.stop.titleConflict' : 'remoteEdit.stop.title', place), {
            fileName,
        })}{/snippet}

    <p id="remote-edit-stop-body" class="type-description">{tString(placeKey(body, place))}</p>

    {#snippet footer()}
        <Button onclick={onTrash}>{tString('remoteEdit.stop.trash')}</Button>
        <Button onclick={onKeep}>{tString('remoteEdit.stop.keep')}</Button>
        <Button variant="primary" isDefault autoFocus onclick={inConflict ? onResolve : onUpload}
            >{tString(placeKey(inConflict ? 'remoteEdit.action.resolve' : 'remoteEdit.stop.upload', place))}</Button
        >
    {/snippet}
</ModalDialog>

<style>
    p {
        margin: 0;
    }
</style>
