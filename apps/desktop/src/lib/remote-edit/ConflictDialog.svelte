<script lang="ts">
    /**
     * A file changed on the server while the person edited it, or while they put its original back.
     * The three ways on, safest first, plus Compare and “Decide later”. Presentational.
     *
     * No default button: two of the answers take somebody's version off the server, so people read
     * first. Where Return presses the focused button (Windows, Linux), “Decide later” has the focus.
     */
    import ModalDialog from '#lib/ui/ModalDialog.svelte'
    import Button from '#lib/ui/Button.svelte'
    import { enterPressesFocusedButton } from '#lib/ui/dialog-keys.js'
    import type { MessageKey } from '#lib/intl/keys.gen.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatByteSize } from '#lib/units/index.js'
    import { formatDateTime } from '#lib/settings/reactive-settings.svelte.js'
    import { placeKey } from './place-words'
    import type {
        RemoteEditConflictAbout,
        RemoteEditConflictAnswer,
        RemoteEditPlace,
        ServerFileFacts,
    } from '#lib/ipc/bindings.js'

    interface Props {
        fileName: string
        place: RemoteEditPlace
        about: RemoteEditConflictAbout
        server: ServerFileFacts
        onAnswer: (answer: RemoteEditConflictAnswer) => void
        /** Opens the compare window; the question stays up. */
        onCompare: () => void
        onLater: () => void
    }

    const { fileName, place, about, server, onAnswer, onCompare, onLater }: Props = $props()

    interface Choice {
        answer: RemoteEditConflictAnswer
        title: MessageKey
        detail: MessageKey
    }

    const CHOICES: Record<RemoteEditConflictAbout, Choice[]> = {
        edit: [
            {
                answer: 'saveMineAsCopy',
                title: 'remoteEdit.conflict.saveCopy',
                detail: 'remoteEdit.conflict.saveCopyDetail',
            },
            {
                answer: 'replaceServers',
                title: 'remoteEdit.conflict.replace',
                detail: 'remoteEdit.conflict.replaceDetail',
            },
            {
                answer: 'useServers',
                title: 'remoteEdit.conflict.useServers',
                detail: 'remoteEdit.conflict.useServersDetail',
            },
        ],
        putBack: [
            {
                answer: 'dropPutBack',
                title: 'remoteEdit.conflict.dropPutBack',
                detail: 'remoteEdit.conflict.dropPutBackDetail',
            },
            {
                answer: 'replaceServers',
                title: 'remoteEdit.conflict.putBackAnyway',
                detail: 'remoteEdit.conflict.putBackAnywayDetail',
            },
            {
                answer: 'useServers',
                title: 'remoteEdit.conflict.useServers',
                detail: 'remoteEdit.conflict.useServersDetail',
            },
        ],
    }

    const facts = $derived(
        server.size === null && server.modifiedAt === null
            ? null
            : tString(placeKey('remoteEdit.conflict.serverFacts', place), {
                  hasSize: server.size === null ? 'no' : 'yes',
                  size: server.size === null ? '' : formatByteSize(server.size),
                  hasDate: server.modifiedAt === null ? 'no' : 'yes',
                  date: server.modifiedAt === null ? '' : formatDateTime(server.modifiedAt),
              }),
    )
</script>

<ModalDialog
    dialogId="remote-edit-conflict"
    titleId="remote-edit-conflict-title"
    ariaDescribedby="remote-edit-conflict-body"
    containerStyle="width: 460px; min-width: 360px"
    resizable="horizontal"
    onclose={onLater}
>
    {#snippet title()}{tString(placeKey('remoteEdit.conflict.title', place), { fileName })}{/snippet}

    <p id="remote-edit-conflict-body" class="type-description">
        {tString(about === 'putBack' ? 'remoteEdit.conflict.bodyPutBack' : 'remoteEdit.conflict.body')}
    </p>
    {#if facts !== null}
        <p class="facts type-caption">{facts}</p>
    {/if}

    <ul class="choices">
        {#each CHOICES[about] as { answer, title, detail } (answer)}
            <li>
                <button
                    type="button"
                    class="choice"
                    data-answer={answer}
                    onclick={() => {
                        onAnswer(answer)
                    }}
                >
                    <span class="choice-title">{tString(placeKey(title, place))}</span>
                    <span class="type-caption">{tString(placeKey(detail, place))}</span>
                </button>
            </li>
        {/each}
    </ul>

    {#snippet footerLeading()}
        <Button onclick={onCompare}>{tString('remoteEdit.conflict.compare')}</Button>
    {/snippet}
    {#snippet footer()}
        <Button autoFocus={enterPressesFocusedButton()} onclick={onLater}
            >{tString('remoteEdit.conflict.later')}</Button
        >
    {/snippet}
</ModalDialog>

<style>
    p {
        margin: 0;
    }

    .facts {
        margin-top: var(--spacing-xs);
    }

    .choices {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
        margin: var(--spacing-md) 0 0;
        padding: 0;
        list-style: none;
    }

    .choice {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xxs);
        width: 100%;
        padding: var(--spacing-sm) var(--spacing-md);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-md);
        background: var(--color-bg-secondary);
        text-align: left;
    }

    .choice:hover {
        background: var(--color-bg-tertiary);
    }

    .choice-title {
        color: var(--color-text-primary);
        font-weight: var(--font-weight-semibold);
    }
</style>
