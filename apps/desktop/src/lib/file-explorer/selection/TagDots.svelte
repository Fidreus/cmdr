<!--
  Finder-tag dot cluster shown at the right edge of a file's Name cell, when no Tags column carries
  the tags. EVERY colored tag collapses into a dot here, a named one in its own color too (the
  same adjusted colors the Tags column's pills use); colourless tags produce no dot but are in the
  label. The hover and the accessible label list every tag by name, color tags included: the dots
  and the `+N` chip can't say which tags they are, and a list "Red, Work" reads like Finder's own.

  Pure presentational: the overflow/cap/colour logic lives in `tag-dots-utils.ts`
  (unit-tested without rendering), the circles in `TagDotCluster.svelte`.
-->
<script lang="ts">
    import type { TagRef } from '#lib/ipc/bindings.js'
    import { tagDotsModel } from './tag-dots-utils'
    import TagDotCluster from './TagDotCluster.svelte'
    import { tooltip } from '#lib/tooltip/tooltip.js'

    interface Props {
        tags: TagRef[] | undefined
    }

    const { tags }: Props = $props()

    const model = $derived(tagDotsModel(tags))
</script>

{#if model.dots.length > 0}
    <span class="tag-dots" role="img" aria-label={model.label} use:tooltip={model.label}>
        <TagDotCluster {model} />
    </span>
{/if}

<style>
    /* The cluster reserves its width via `tagClusterWidthPx`; keep the gap in sync with
       `TAG_CLUSTER_GAP` in `tag-dots-utils.ts`. It takes the pointer so the hover tooltip shows;
       a click on it still bubbles to the row. */
    .tag-dots {
        display: inline-flex;
        align-items: center;
        flex-shrink: 0;
        /* TAG_CLUSTER_GAP */
        margin-left: 5px;
    }
</style>
