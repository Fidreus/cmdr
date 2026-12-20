<!--
  The overlapping Finder-tag circles, ForkLift-style, leftmost on top; past three, two dots plus a faint
  `+N` chip. Shared by the Name cell (`TagDots.svelte`) and the Tags column (`TagsCell.svelte`), so
  the two draw the same circles from the same model (`dotClusterModel`).

  Purely visual (`aria-hidden`): the caller names what the circles stand for.
-->
<script lang="ts">
    import { formatInteger } from '#lib/intl/number-format.js'
    import { tagColorVar, type DotClusterModel } from './tag-dots-utils'

    interface Props {
        model: DotClusterModel
    }

    const { model }: Props = $props()
</script>

<span class="dot-cluster" aria-hidden="true">
    {#each model.dots as dot, i (i)}
        <span
            class="tag-dot"
            style="background-color: {tagColorVar(dot.color)}; z-index: {model.dots.length - i};"
            aria-hidden="true"
        ></span>
    {/each}
    {#if model.overflowCount > 0}
        <span class="tag-chip" aria-hidden="true">+{formatInteger(model.overflowCount)}</span>
    {/if}
</span>

<style>
    /* The width comes from `dotClusterWidthPx`; keep these values in sync with the constants in
       `tag-dots-utils.ts`. */
    .dot-cluster {
        display: inline-flex;
        align-items: center;
        flex-shrink: 0;
    }

    .tag-dot {
        position: relative;
        /* TAG_DOT_SIZE */
        width: 10px;
        height: 10px;
        box-sizing: border-box;
        border-radius: var(--radius-full);
        border: 1px solid var(--color-tag-border);
    }

    /* Overlap each subsequent dot by TAG_DOT_SIZE - TAG_DOT_OVERLAP_OFFSET (5px).
       Inline z-index keeps the leftmost dot on top (Finder order). */
    .tag-dot:not(:first-child),
    .tag-chip {
        margin-left: -5px;
    }

    .tag-chip {
        position: relative;
        z-index: 0;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        height: 10px;
        min-width: 16px;
        padding: 0 3px;
        box-sizing: border-box;
        border-radius: var(--radius-sm);
        border: 1px solid var(--color-tag-border);
        background-color: var(--color-bg-tertiary);
        color: var(--color-text-secondary); /* allowed-typography: pairs with the 8px badge size below */
        /* Tiny overflow badge; below the smallest font-size token, so raw px. */
        font-size: 8px; /* allowed-typography: a badge below the smallest token */
        line-height: var(--font-line-height-flat);
        font-variant-numeric: tabular-nums;
    }
</style>
