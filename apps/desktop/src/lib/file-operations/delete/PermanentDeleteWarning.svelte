<script lang="ts">
    /**
     * Why this delete skips the trash. Archive deletes are permanent (no Trash inside a zip); a
     * selection holding online-only cloud content says so in its own words, since the person
     * pressed Trash and got a delete; so do items in the trash already, and a trash turned off in Settings; other no-trash
     * volumes get the generic text.
     */
    import type { Snippet } from 'svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import DeleteWarningBanner from './DeleteWarningBanner.svelte'
    import type { CloudOnlineOnlyExtent } from './delete-dialog-utils'

    interface Props {
        isArchive: boolean
        /** The items sit inside a signed app or code package, which any edit leaves unsigned. */
        pathCrossesSignedPackage: boolean
        /** How many items, when every one is in the trash already, so deleting them is what's left. */
        alreadyInTrashCount: number | null
        trashOffInSettings: boolean
        onlineOnlyExtent: CloudOnlineOnlyExtent | null
        supportsTrash: boolean
    }

    const {
        isArchive,
        pathCrossesSignedPackage,
        alreadyInTrashCount,
        trashOffInSettings,
        onlineOnlyExtent,
        supportsTrash,
    }: Props = $props()
</script>

{#snippet strong(children: Snippet)}<strong>{@render children()}</strong>{/snippet}

<DeleteWarningBanner icon="triangle-alert">
    <p id="delete-warning-text" class="type-caption">
        {#if isArchive}
            <strong>{tString('fileOperations.delete.archiveWarningStrong')}</strong>
            {tString('fileOperations.delete.archiveWarningRest')}
            {#if pathCrossesSignedPackage}
                {tString('fileOperations.archive.signedPackageWarning')}
            {/if}
        {:else if alreadyInTrashCount !== null}
            {tString('fileOperations.delete.alreadyInTrashWarning', { count: alreadyInTrashCount })}
        {:else if trashOffInSettings}
            <strong>{tString('fileOperations.delete.trashTurnedOffWarningStrong')}</strong>
            {tString('fileOperations.delete.trashTurnedOffWarningRest')}
        {:else if onlineOnlyExtent !== null}
            <!-- Two whole sentences, not a shared stem plus a fork: they differ
                 mid-paragraph and in which remedies they can offer, and only one
                 of them can say "deselect the online-only files". -->
            {#if onlineOnlyExtent === 'all'}
                <Trans key="fileOperations.delete.cloudOnlineOnlyAllWarning" snippets={{ strong }} />
            {:else}
                <Trans key="fileOperations.delete.cloudOnlineOnlyMixedWarning" snippets={{ strong }} />
            {/if}
        {:else if !supportsTrash}
            <strong>{tString('fileOperations.delete.noTrashWarningStrong')}</strong>
            {tString('fileOperations.delete.noTrashWarningRest')}
        {/if}
    </p>
</DeleteWarningBanner>
