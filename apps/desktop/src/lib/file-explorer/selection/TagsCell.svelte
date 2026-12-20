<!--
  The Full view's Tags cell. A tag that is one of Finder's seven system colors (named "Red" at red)
  draws as an overlapping circle, the same cluster the Name cell uses; a named tag draws as a pill with
  its name written inside its color (a colorless one, a neutral pill). Dots first, then the pills, each
  in Finder's order. Overflow clips with an ellipsis on the last pill, and the hover lists every tag.

  Pure presentational: the parts and their geometry come from `views/tags-cell.ts`, the same
  functions the width measurer calls, so text and width can't drift apart. The pill's colors are
  the adjusted `--color-tag-*` tokens (`tag-colors.ts`), the ink `--color-tag-ink`.
-->
<script lang="ts">
    import type { TagRef } from '#lib/ipc/bindings.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { tagColorVar } from './tag-dots-utils'
    import TagDotCluster from './TagDotCluster.svelte'
    import {
        TAGS_CELL_PART_GAP,
        TAG_PILL_BORDER,
        TAG_PILL_HEIGHT,
        TAG_PILL_PADDING_X,
        tagsCellDotCluster,
        tagsCellLabel,
        tagsCellParts,
    } from '../views/tags-cell'

    interface Props {
        tags: TagRef[] | undefined
    }

    const { tags }: Props = $props()

    const parts = $derived(tagsCellParts(tags))
    const label = $derived(tagsCellLabel(parts))
    const cluster = $derived(tagsCellDotCluster(parts))
    const pills = $derived(parts.filter((part) => part.shape === 'pill'))
</script>

{#if parts.length > 0}
    <span class="tags-cell" style:gap="{TAGS_CELL_PART_GAP}px" use:tooltip={label}>
        {#if cluster.dots.length > 0}
            <TagDotCluster model={cluster} />
        {/if}
        {#each pills as pill, i (i)}
            <span
                class="tag-pill"
                class:neutral={pill.color === undefined}
                style:background-color={pill.color === undefined ? undefined : tagColorVar(pill.color)}
                style:height="{TAG_PILL_HEIGHT}px"
                style:padding="0 {TAG_PILL_PADDING_X}px"
                style:border-width="{TAG_PILL_BORDER}px"
            >
                <span class="tag-pill-name">{pill.name}</span>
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

    .tag-pill {
        display: inline-flex;
        align-items: center;
        flex-shrink: 0;
        box-sizing: border-box;
        border-style: solid;
        border-color: var(--color-tag-border);
        border-radius: var(--radius-full);
        color: var(--color-tag-ink);
        line-height: var(--font-line-height-flat);
    }

    /* A tag with no color: a quiet pill in the pane's own greys. */
    .tag-pill.neutral {
        background-color: var(--color-bg-tertiary);
        color: var(--color-text-primary);
    }

    /* The last pill gives way first, with an ellipsis, when the track is narrower than the cell. */
    .tag-pill:last-child {
        flex-shrink: 1;
        min-width: 0;
    }

    .tag-pill-name {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
</style>
