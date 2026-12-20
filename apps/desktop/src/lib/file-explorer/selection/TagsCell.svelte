<!--
  The Full view's Tags cell: per tag, a color dot (when the tag has one) and its name; a colorless tag
  shows its name alone. Overflow clips with an ellipsis, and the hover text lists every tag.

  Pure presentational: the parts and their geometry come from `views/tags-cell.ts`, the same
  functions the width measurer calls, so text and width can't drift apart.
-->
<script lang="ts">
    import type { TagRef } from '#lib/ipc/bindings.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { TAG_DOT_SIZE, tagColorVar } from './tag-dots-utils'
    import { TAGS_CELL_DOT_GAP, TAGS_CELL_PART_GAP, tagsCellLabel, tagsCellParts } from '../views/tags-cell'

    interface Props {
        tags: TagRef[] | undefined
    }

    const { tags }: Props = $props()

    const parts = $derived(tagsCellParts(tags))
    const label = $derived(tagsCellLabel(parts))
</script>

{#if parts.length > 0}
    <span class="tags-cell" style:gap="{TAGS_CELL_PART_GAP}px" use:tooltip={label}>
        {#each parts as part, i (i)}
            <span class="tag" style:gap="{TAGS_CELL_DOT_GAP}px">
                {#if part.color !== undefined}
                    <span
                        class="tag-dot"
                        style:background-color={tagColorVar(part.color)}
                        style:width="{TAG_DOT_SIZE}px"
                        style:height="{TAG_DOT_SIZE}px"
                        aria-hidden="true"
                    ></span>
                {/if}
                <span class="tag-name">{part.name}</span>
            </span>
        {/each}
    </span>
{/if}

<style>
    .tags-cell {
        display: flex;
        align-items: center;
        min-width: 0;
        overflow: hidden;
        white-space: nowrap;
    }

    .tag {
        display: inline-flex;
        align-items: center;
        flex-shrink: 0;
    }

    /* The last tag gives way first, with an ellipsis, when the track is narrower than the cell. */
    .tag:last-child {
        flex-shrink: 1;
        min-width: 0;
    }

    .tag-dot {
        flex-shrink: 0;
        box-sizing: border-box;
        border-radius: var(--radius-full);
        border: 1px solid var(--color-tag-border);
    }

    .tag-name {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
</style>
