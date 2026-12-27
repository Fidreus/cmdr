<script lang="ts">
    /** One file being edited: what it is, where it lives, how its newest save is doing, and what can be done. */
    import type { RemoteEdit } from '#lib/ipc/bindings.js'
    import Button from '#lib/ui/Button.svelte'
    import ProgressBar from '#lib/ui/ProgressBar.svelte'
    import Switch from '#lib/ui/Switch.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { ACTION_KEYS, editActions, editStateWords, folderWords, isMainAction, unsureWords } from './edit-words'
    import { placeKey } from './place-words'
    import { runEditAction, setAutoUpload } from './remote-edit-actions'
    import { serverNameOf } from './remote-edit-state.svelte'

    interface Props {
        edit: RemoteEdit
    }

    const { edit }: Props = $props()

    const serverName = $derived(serverNameOf(edit))
    const folder = $derived(folderWords(edit.path))
    const words = $derived(editStateWords(edit, { serverName, nowMs: Date.now() }))
    const actions = $derived(editActions(edit))
    const isOver = $derived(edit.status.type === 'ending')
    const nameId = $derived(`remote-edit-name-${edit.sessionId}`)
</script>

<div class="row">
    <div class="head">
        <span class="name" id={nameId} use:tooltip={{ text: edit.fileName, overflowOnly: true }}
            >{edit.fileName}</span
        >
        {#if serverName !== null}
            <span class="server type-caption" use:tooltip={{ text: serverName, overflowOnly: true }}>{serverName}</span>
        {/if}
    </div>
    <p class="folder type-caption" use:tooltip={{ text: folder, overflowOnly: true }}>{folder}</p>

    <p class="state type-caption" class:ok={words.tone === 'ok'} class:attention={words.tone === 'attention'}>
        {words.text}
    </p>
    {#if words.progress !== undefined}
        <div class="bar">
            <ProgressBar
                value={words.progress}
                size="sm"
                ariaLabel={tString(
                    placeKey(
                        edit.status.type === 'opening' ? 'remoteEdit.row.downloadAria' : 'remoteEdit.row.uploadAria',
                        edit.place,
                    ),
                    { fileName: edit.fileName },
                )}
                ariaValuetext={words.text}
            />
        </div>
    {/if}

    {#if edit.status.type !== 'opening'}
        <div class="auto">
            <Switch
                checked={edit.autoUpload}
                disabled={isOver}
                ariaDescribedBy={nameId}
                onCheckedChange={(enabled: boolean) => void setAutoUpload(edit.sessionId, enabled)}
                >{tString(placeKey('remoteEdit.row.autoUpload', edit.place))}</Switch
            >
        </div>
    {/if}
    {#if edit.turnedManual && !edit.autoUpload}
        <p class="note type-caption">{tString(placeKey('remoteEdit.notify.manualBody', edit.place))}</p>
    {/if}
    {#if edit.original === 'tooBig'}
        <p class="note type-caption">{tString('remoteEdit.row.tooBig')}</p>
    {/if}
    {#if edit.ownerChanged}
        <p class="note type-caption">{tString(placeKey('remoteEdit.row.ownerChanged', edit.place))}</p>
    {/if}
    {#if edit.attributesUnsure}
        <p class="note type-caption">{unsureWords(edit.place)}</p>
    {/if}

    <div class="actions">
        {#each actions as action (action)}
            <Button
                size="mini"
                variant={isMainAction(action) ? 'primary' : 'secondary'}
                aria-describedby={nameId}
                onclick={() => {
                    runEditAction(action, edit)
                }}>{tString(placeKey(ACTION_KEYS[action], edit.place))}</Button
            >
        {/each}
    </div>
</div>

<style>
    .row {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xxs);
    }

    .head {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: var(--spacing-md);
    }

    .name {
        min-width: 0;
        overflow: hidden;
        color: var(--color-text-primary);
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .server {
        flex-shrink: 0;
        max-width: 45%;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    p {
        margin: 0;
    }

    .folder {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .state {
        margin-top: var(--spacing-xs);
        color: var(--color-text-primary);
    }

    .state.ok {
        color: var(--color-allow);
    }

    .state.attention {
        color: var(--color-warning-text);
    }

    .bar {
        display: flex;
        padding: var(--spacing-xxs) 0;
    }

    .auto {
        margin-top: var(--spacing-xs);
    }

    .actions {
        display: flex;
        flex-wrap: wrap;
        gap: var(--spacing-xs);
        margin-top: var(--spacing-sm);
    }
</style>
