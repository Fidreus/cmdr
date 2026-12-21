<script lang="ts">
    /**
     * "Rename tag", opened with ⌘R on a tag in the tag editor. It names its reach out loud:
     * three scopes (this folder, this folder and everything inside, Spotlight on this disk), a
     * live count before anything runs, a warning when the new name already exists (a merge, in
     * that tag's color), and a line saying what stays untouched. Confirm starts a managed
     * operation (`start_tag_rename`) with progress, Stop, and Undo in the progress dialog.
     *
     * The count re-runs as the scope or name changes, the previous one stopped
     * (`cancel_tag_rename_count`). Return confirms only once a count has answered, and the
     * button repeats that count, so Return never surprises.
     */
    import { onDestroy } from 'svelte'
    import ModalDialog from '#lib/ui/ModalDialog.svelte'
    import Button from '#lib/ui/Button.svelte'
    import TextInput from '#lib/ui/TextInput.svelte'
    import RadioGroup from '#lib/ui/RadioGroup.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatInteger } from '#lib/intl/number-format.js'
    import { getAppLogger } from '#lib/logging/logger.js'
    import { cancelTagRenameCount, countTagRename, getTagSuggestions } from '#lib/tauri-commands/index.js'
    import type {
        TagRef,
        TagRenameCountRefusal,
        TagRenameCountReply,
        TagRenameRequest,
        TagRenameScope,
    } from '#lib/ipc/bindings.js'
    import type { MessageKey } from '#lib/intl/keys.gen.js'
    import { isWritableTagName, tagKey } from './tag-editor-model'
    import { mergeColorFor, tagColorNameKey } from './tag-rename-model'

    const log = getAppLogger('fileExplorer')

    interface Props {
        /** The tag being renamed. */
        tag: { name: string; color: number }
        volumeId: string
        /** The pane's folder, where the scopes start. */
        folderPath: string
        onConfirm: (request: TagRenameRequest, itemCount: number) => void
        onCancel: () => void
    }

    const { tag, volumeId, folderPath, onConfirm, onCancel }: Props = $props()

    const uid = $props.id()
    let newName = $state(tag.name)
    let scope = $state<TagRenameScope>('folderAndInside')
    let count = $state<TagRenameCountReply | null>(null)
    /** The new name `count` was taken for: its merge color only holds for that name. */
    let countedTo = $state<string | null>(null)
    let counting = $state(false)
    /** Why the last count has no number, `null` when it has one. */
    let countRefusal = $state<TagRenameCountRefusal['kind'] | null>(null)
    let suggestions = $state<TagRef[]>([])
    let countRequest: string | null = null

    const trimmed = $derived(newName.trim())
    const nameIsWritable = $derived(isWritableTagName(trimmed))
    const unchanged = $derived(trimmed === tag.name)
    // The count's answer when it's for this name (Finder's registry, then what the scope carries),
    // else the suggestions' until it lands.
    const mergeColor = $derived(
        count !== null && countedTo === trimmed && count.mergeColor !== null
            ? count.mergeColor
            : mergeColorFor(tag.name, trimmed, suggestions),
    )
    const merges = $derived(mergeColor !== null || (count?.carryingTarget ?? 0) > 0)
    const canRename = $derived(nameIsWritable && !unchanged && count !== null && count.carrying > 0 && !counting)
    const folderName = $derived(folderPath.slice(folderPath.replace(/\/$/, '').lastIndexOf('/') + 1) || folderPath)

    void loadSuggestions()

    async function loadSuggestions(): Promise<void> {
        try {
            suggestions = await getTagSuggestions()
        } catch (error) {
            log.warn('Rename tag: reading suggestions threw: {error}', { error })
        }
    }

    function request(): TagRenameRequest {
        return {
            from: tag.name,
            to: trimmed,
            mergeColor: tagKey(trimmed) === tagKey(tag.name) ? null : mergeColor,
            scope,
            folder: folderPath,
        }
    }

    $effect(() => {
        // Re-count whenever the scope or the name (a merge's other side) changes.
        const asked = { scope, to: trimmed }
        void recount(asked.scope, asked.to)
    })

    async function recount(_scope: TagRenameScope, to: string): Promise<void> {
        if (countRequest !== null) void cancelTagRenameCount(countRequest)
        const id = `${uid}-${String(Date.now())}-${Math.random().toString(36).slice(2)}`
        countRequest = id
        counting = true
        const name = isWritableTagName(to) ? to : tag.name
        let answer: TagRenameCountReply | null = null
        let refusal: TagRenameCountRefusal['kind'] | null = null
        try {
            const result = await countTagRename(volumeId, { ...request(), to: name }, id)
            if (result.status === 'ok') answer = result.data
            else refusal = result.error.kind
        } catch (error) {
            log.warn('Rename tag: the count threw: {error}', { error })
            refusal = 'couldNotCount'
        }
        // A stopped count was replaced by a newer one, which owns the line.
        if (countRequest !== id || refusal === 'stopped') return
        countRequest = null
        counting = false
        count = answer
        countedTo = answer === null ? null : to
        countRefusal = refusal
    }

    /** What the count line says when there's no number. */
    function refusalKey(kind: TagRenameCountRefusal['kind']): MessageKey {
        switch (kind) {
            case 'spotlightTimedOut':
                return 'fileExplorer.tagRename.spotlightTimedOut'
            case 'spotlightUnavailable':
                return 'fileExplorer.tagRename.spotlightUnavailable'
            case 'couldNotCount':
            case 'stopped':
                return 'fileExplorer.tagRename.couldNotCount'
            case 'notSearchableHere':
                return 'fileExplorer.tagRename.cantCount'
        }
    }

    onDestroy(() => {
        if (countRequest !== null) void cancelTagRenameCount(countRequest)
    })

    function confirm(): void {
        if (!canRename || count === null) return
        onConfirm(request(), count.carrying)
    }

    function onkeydown(e: KeyboardEvent): void {
        const plain = !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey
        if (plain && e.key === 'Enter' && canRename) {
            e.preventDefault()
            e.stopPropagation()
            confirm()
        }
    }

    const scopeItems = $derived([
        {
            value: 'thisFolder',
            label: tString('fileExplorer.tagRename.scopeFolder'),
            description: tString('fileExplorer.tagRename.scopeFolderNote', { folder: folderName }),
        },
        {
            value: 'folderAndInside',
            label: tString('fileExplorer.tagRename.scopeInside'),
            description: tString('fileExplorer.tagRename.scopeInsideNote', { folder: folderName }),
        },
        {
            value: 'spotlight',
            label: tString('fileExplorer.tagRename.scopeSpotlight'),
            description: tString('fileExplorer.tagRename.scopeSpotlightNote'),
        },
    ])

    const countLine = $derived.by(() => {
        if (!counting && countRefusal !== null) return tString(refusalKey(countRefusal))
        if (counting || count === null) return tString('fileExplorer.tagRename.counting')
        return tString('fileExplorer.tagRename.found', {
            count: count.carrying,
            countText: formatInteger(count.carrying),
            name: tag.name,
        })
    })
</script>

<ModalDialog titleId="tag-rename-title" dialogId="tag-rename" onclose={onCancel} {onkeydown} containerStyle="width: 460px">
    {#snippet title()}{tString('fileExplorer.tagRename.title')}{/snippet}
    <div class="body">
        <label class="label type-small" for="{uid}-name">{tString('fileExplorer.tagRename.newNameFor', { name: tag.name })}</label>
        <TextInput
            id="{uid}-name"
            bind:value={newName}
            invalid={!nameIsWritable}
            autocomplete="off"
            spellcheck="false"
            data-testid="tag-rename-name"
        />
        <div class="label type-small">{tString('fileExplorer.tagRename.where')}</div>
        <RadioGroup
            value={scope}
            items={scopeItems}
            ariaLabel={tString('fileExplorer.tagRename.where')}
            onValueChange={(value) => {
                scope = value as TagRenameScope
            }}
        />
        <p class="count" aria-live="polite" data-testid="tag-rename-count">{countLine}</p>
        {#if merges && nameIsWritable && !unchanged && tagKey(trimmed) !== tagKey(tag.name)}
            <p class="warn type-small" data-testid="tag-rename-merge">
                {tString('fileExplorer.tagRename.mergeWarning', {
                    name: trimmed,
                    count: count?.carryingTarget ?? 0,
                    countText: formatInteger(count?.carryingTarget ?? 0),
                    colorName: tString(tagColorNameKey(mergeColor ?? 0)),
                })}
            </p>
        {/if}
        <p class="note type-small">{tString('fileExplorer.tagRename.outsideNote', { name: tag.name })}</p>
    </div>
    {#snippet footer()}
        <Button variant="secondary" onclick={onCancel}>{tString('fileExplorer.tagRename.cancel')}</Button>
        <Button variant="primary" isDefault disabled={!canRename} onclick={confirm}
            >{count !== null && !counting
                ? tString('fileExplorer.tagRename.confirm', {
                      count: count.carrying,
                      countText: formatInteger(count.carrying),
                  })
                : tString('fileExplorer.tagRename.confirmUncounted')}</Button
        >
    {/snippet}
</ModalDialog>


<style>
    .body {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
        color: var(--color-text-secondary);
    }

    .label {
        margin-top: var(--spacing-xs);
    }

    .count {
        margin: var(--spacing-xs) 0 0;
        color: var(--color-text-primary);
    }

    .warn {
        margin: 0;
        padding: var(--spacing-xs) var(--spacing-sm);
        border-radius: var(--radius-md);
        background: var(--color-warning-bg);
    }

    .note {
        margin: 0;
        padding: var(--spacing-xs) var(--spacing-sm);
        border-radius: var(--radius-md);
        background: var(--color-bg-secondary);
    }
</style>
