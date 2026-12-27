<script lang="ts">
    /**
     * Files on servers being edited in other apps: what the corner item says, a list row in every
     * state, and the toasts, all without a server. The buttons run the real commands, which have no
     * such files, so they answer with a toast at most. The dialogs are in Debug > Soft dialogs.
     */
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import Button from '#lib/ui/Button.svelte'
    import RemoteEditRow from '#lib/remote-edit/RemoteEditRow.svelte'
    import { chipWords, editChip } from '#lib/remote-edit/edit-words.js'
    import { editFixtures } from '#lib/remote-edit/edit-fixtures.js'
    import { sayNews, sayOpenEnded, sayOpening, syncOrphanToast } from '#lib/remote-edit/edit-toasts.js'
    import type { EditNews } from '#lib/remote-edit/edit-news.js'
    import type { RemoteEditNotOpened } from '#lib/ipc/bindings.js'

    const edits = editFixtures(Date.now())
    const chips = $derived(
        ['clean', 'uploading', 'manual', 'waiting', 'conflict'].map((id) => {
            const edit = edits.filter((one) => one.sessionId === id)
            return editChip(edit)
        }),
    )
    const [opening] = edits
    const saved = edits.find((edit) => edit.sessionId === 'saved') ?? opening
    const inAZip = edits.find((edit) => edit.sessionId === 'zip-saved') ?? opening
    const manual = edits.find((edit) => edit.sessionId === 'manual') ?? opening

    const news: { label: string; item: EditNews }[] = [
        { label: 'First save', item: { type: 'firstSave', edit: saved } },
        { label: 'First save, by hand', item: { type: 'firstSave', edit: manual } },
        { label: 'Stopped', item: { type: 'stopped', edit: saved, trashed: false, offersPutBack: true } },
        { label: 'Stopped, edit trashed', item: { type: 'stopped', edit: saved, trashed: true, offersPutBack: false } },
        {
            label: 'Copy saved',
            item: {
                type: 'savedAsNew',
                edit: { ...saved, fileName: 'index (my edit).html' },
                wish: { type: 'saveCopy', fileName: 'index.html' },
            },
        },
        { label: 'Using the server’s', item: { type: 'usingServers', edit: saved } },
        { label: 'Original is back', item: { type: 'putBackDone', edit: saved } },
        { label: 'First save, zip', item: { type: 'firstSave', edit: inAZip } },
        { label: 'Original is back, zip', item: { type: 'putBackDone', edit: inAZip } },
        { label: 'One kept from last time', item: { type: 'kept', edits: [manual] } },
        { label: 'Several kept from last time', item: { type: 'kept', edits: [manual, saved] } },
    ]

    const notOpened: RemoteEditNotOpened[] = [
        { type: 'tooLarge', size: 5_400_000_000, limit: 2_147_483_648 },
        { type: 'noLocalRoom' },
        { type: 'gone' },
        { type: 'notAFile' },
        { type: 'noPermission' },
        { type: 'serverAway' },
        { type: 'unreadable' },
        { type: 'passwordProtected' },
    ]

    function sayNotOpened(why: RemoteEditNotOpened): void {
        const { volumeId, path, fileName, place } = why.type === 'passwordProtected' ? inAZip : saved
        sayOpenEnded(
            { volumeId, path, fileName, place, outcome: { type: 'notOpened', why } },
            { alreadyEdited: false },
        )
    }
</script>

<SectionCard id="components-remote-edit" label="Files being edited">
    <div class="parts">
        <div class="chips">
            {#each chips as chip (chip?.kind ?? '')}
                {#if chip !== null}
                    <span class="chip type-fine-print" class:attention={chip.attention}>
                        {chipWords(chip.kind, 1)}
                    </span>
                {/if}
            {/each}
        </div>
        <div class="rows">
            {#each edits as edit (edit.sessionId)}
                <div class="row"><RemoteEditRow {edit} /></div>
            {/each}
        </div>
        <div class="buttons">
            {#each news as { label, item } (label)}
                <Button
                    size="mini"
                    onclick={() => {
                        sayNews(item)
                    }}>{label}</Button
                >
            {/each}
            <Button
                size="mini"
                onclick={() => {
                    sayOpening(opening)
                }}>Opening</Button
            >
            <Button
                size="mini"
                onclick={() => {
                    syncOrphanToast([{ orphanId: 'dev', fileName: 'site.conf', fileCount: 2 }])
                }}>Leftover files</Button
            >
            {#each notOpened as why (why.type)}
                <Button
                    size="mini"
                    onclick={() => {
                        sayNotOpened(why)
                    }}>Didn’t open: {why.type}</Button
                >
            {/each}
        </div>
    </div>
</SectionCard>

<style>
    .parts {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-lg);
    }

    .chips,
    .buttons {
        display: flex;
        flex-wrap: wrap;
        gap: var(--spacing-sm);
    }

    .chip {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .chip.attention {
        color: var(--color-warning-text);
    }

    .rows {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
        gap: var(--spacing-lg);
    }

    .row {
        min-width: 0;
        padding: var(--spacing-md);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-md);
        background: var(--color-bg-secondary);
    }
</style>
