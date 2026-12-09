<script lang="ts">
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { displayPath } from '#lib/utils/display-path.js'
    import { shownFolderName } from './transfer-dialog-utils'

    interface Props {
        sourcePath: string
        destinationPath: string
        /** Which pane the files are heading for: 'left' reads destination ← source,
         *  'right' reads source → destination. Omitted when there is no pane to be
         *  relative to (a dialog that adopted an operation started elsewhere knows
         *  the two paths and nothing about panes), where the arrow simply means
         *  "from → to" — the same thing the queue row shows. */
        direction?: 'left' | 'right'
        /** Override for the source label. Used when the path basename isn't a
         *  user-meaningful name (an MTP storage root, where the basename is a raw
         *  storage id). Falls back to the path basename when undefined. */
        sourceLabel?: string
        /** Override for the destination label. Same fallback as `sourceLabel`. */
        destinationLabel?: string
        /** For a dialog that names this row as its description (`aria-describedby`). */
        id?: string
    }

    const { sourcePath, destinationPath, direction, sourceLabel, destinationLabel, id }: Props = $props()

    const sourceName = $derived(sourceLabel ?? shownFolderName(sourcePath))
    const destinationName = $derived(destinationLabel ?? shownFolderName(destinationPath))
</script>

<div class="direction-indicator type-caption" {id}>
    {#if direction !== 'left'}
        <span class="folder-name source" use:tooltip={{ text: displayPath(sourcePath), overflowOnly: true }}>{sourceName}</span>
        <span class="arrow">&#x2192;</span>
        <span class="folder-name destination" use:tooltip={{ text: displayPath(destinationPath), overflowOnly: true }}
            >{destinationName}</span
        >
    {:else}
        <span class="folder-name destination" use:tooltip={{ text: displayPath(destinationPath), overflowOnly: true }}
            >{destinationName}</span
        >
        <span class="arrow">&#x2190;</span>
        <span class="folder-name source" use:tooltip={{ text: displayPath(sourcePath), overflowOnly: true }}>{sourceName}</span>
    {/if}
</div>

<style>
    .direction-indicator {
        display: flex;
        align-items: center;
        justify-content: flex-start;
        gap: var(--spacing-md);
    }

    /* Content-width so the source → destination group reads left-aligned; each name
       shrinks with an ellipsis when the row is tight, rather than padding out to fill. */
    .folder-name {
        flex: 0 1 auto;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        font-weight: var(--font-weight-medium);
    }

    /* Color based on source/destination */
    .folder-name.source {
        color: var(--color-text-primary);
    }

    .folder-name.destination {
        color: var(--color-accent-text);
    }

    .arrow {
        flex-shrink: 0;
        font-size: var(--font-size-md); /* allowed-typography: arrow glyph, resets size and colour inside a caption line */
        color: var(--color-text-tertiary); /* allowed-typography: arrow glyph, resets size and colour inside a caption line */
    }
</style>
