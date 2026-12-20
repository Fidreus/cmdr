<script lang="ts">
    /**
     * Where the tag editor's two surfaces render: the popover at the cursor row, and the rename
     * dialog ⌘R opens in its place. The slots are `dialogs/tag-editor-slots.svelte.ts`'s; this
     * draws them and raises the apply's toast (with its Undo).
     */
    import { addToast } from '#lib/ui/toast/index.js'
    import type { TagEditReply, TagRenameRequest } from '#lib/ipc/bindings.js'
    import type { TagEditorOpening, TagRenameOpening } from '../pane/dialogs/tag-editor-slots.svelte'
    import TagEditorPopover from './TagEditorPopover.svelte'
    import TagRenameDialog from './TagRenameDialog.svelte'
    import TagEditToast from './TagEditToast.svelte'

    interface Props {
        editor: TagEditorOpening | null
        rename: TagRenameOpening | null
        onEditorClose: () => void
        onRename: (tag: { name: string; color: number }) => void
        onRenameConfirm: (request: TagRenameRequest, itemCount: number) => void
        onRenameCancel: () => void
    }

    const { editor, rename, onEditorClose, onRename, onRenameConfirm, onRenameCancel }: Props = $props()

    function onApplied(reply: TagEditReply): void {
        if (reply.changed === 0 || reply.operationId === null) return
        addToast(TagEditToast, {
            id: 'tag-editor-applied',
            props: { changed: reply.changed, operationId: reply.operationId },
            timeoutMs: 8000,
        })
    }
</script>

{#if editor}
    {#key editor}
        <TagEditorPopover
            anchor={editor.anchor}
            listingId={editor.listingId}
            paths={editor.paths}
            itemName={editor.itemName}
            onClose={onEditorClose}
            {onApplied}
            {onRename}
        />
    {/key}
{/if}

{#if rename}
    {#key rename}
        <TagRenameDialog
            tag={rename.tag}
            volumeId={rename.volumeId}
            folderPath={rename.folderPath}
            onConfirm={onRenameConfirm}
            onCancel={onRenameCancel}
        />
    {/key}
{/if}
