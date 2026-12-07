<script lang="ts">
    /**
     * A path as the location bar draws it: its segments in the secondary tone, separators
     * quieter, a `.git` portal in its own hue, and every segment kept on screen by the width fit
     * (`breadcrumb-fit.ts`): a long one shows its start and end around a middle `…`, and a
     * shortened one speaks (and, unclickable, shows in a tooltip) its full name.
     *
     * Two hosts: the pane's location bar (`../pane/chrome/LocationBar.svelte`), whose ancestors
     * are buttons that navigate, and the Synchronize folders dialog, whose paths only read
     * (no `onSegmentClick`). Inherits the host's font size; the host sets it (`type-small`).
     */
    import { tString } from '#lib/intl/messages.svelte.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { hasSeparatorBefore } from './breadcrumb-fit'
    import { createBreadcrumbFit } from './breadcrumb-fit-observer.svelte'
    import type { BreadcrumbPathSegment } from './path-segments'

    interface Props {
        segments: readonly BreadcrumbPathSegment[]
        /** What sits between the names: `\` for a Windows local path, `/` everywhere else. */
        separator: string
        /** A clickable segment's click; leave it out for a read-only path. */
        onSegmentClick?: (target: string) => void
    }

    const { segments, separator, onSegmentClick }: Props = $props()

    const fit = createBreadcrumbFit(() => segments.map((seg) => seg.text))
</script>

<!-- A middle-truncated segment shows its short form and speaks its full name. -->
<span class="path" use:fit.observe>{#each segments as seg, i (i)}{@const shown = fit.shown[i] ?? seg.text}{#if hasSeparatorBefore(i, seg.text)}<span class="path-sep">{separator}</span>{/if}{#if seg.target !== null && onSegmentClick}<button
                type="button"
                class="path-segment"
                class:git-portal={seg.gitPortal}
                use:tooltip={tString('fileExplorer.breadcrumb.navigateTooltip', { path: seg.displayPath ?? seg.text })}
                onclick={() => { onSegmentClick(seg.target as string); }}
            >{#if shown === seg.text}{seg.text}{:else}<span aria-hidden="true">{shown}</span><span class="sr-only">{seg.text}</span>{/if}</button>{:else}<span class:git-portal={seg.gitPortal} use:tooltip={shown === seg.text ? '' : seg.text}>{#if shown === seg.text}{seg.text}{:else}<span aria-hidden="true">{shown}</span><span class="sr-only">{seg.text}</span>{/if}</span>{/if}{/each}</span>

<style>
    /* The location bar's vertical padding, moved inside `.path` (padding in, equal negative margin
       out, so nothing moves): `overflow: hidden` clips at the padding box, and the segments'
       hit areas below need that room to reach the bar's full height. Layout-neutral in any host. */
    .path {
        font-family: var(--font-system) sans-serif;
        color: var(--color-text-secondary);
        /* No `text-overflow: ellipsis`: an overflowing path rests scrolled to its end (the folder
           you're in), and WebKit elides the line at the box's unscrolled edge, painting nothing
           past it. The fit's own `…` already marks every shortened segment. */
        overflow: hidden;
        white-space: nowrap;
        flex: 1;
        min-width: 0;
        padding: var(--spacing-sm) 0 var(--spacing-xs);
        margin: calc(-1 * var(--spacing-sm)) 0 calc(-1 * var(--spacing-xs));
    }

    /* Clickable ancestor segments: bare inline buttons (no chrome), inheriting
       the breadcrumb's color, brightening to the primary text color on hover so
       the click affordance is visible. Cursor stays the app-wide default (only
       `LinkButton` opts into a pointer).
       The click target is bigger than the text (WCAG 2.5.8): padding grows it to the bar's
       full height and 3px into the `/` on each side, and the equal negative margin keeps the
       layout byte-identical. The floor only reaches names up to about three letters, whose
       text it centers; `SEGMENT_MIN_HIT_WIDTH_PX` in `breadcrumb-fit.ts` has the number's why,
       and the fit reserves its room. */
    .path-segment {
        font: inherit;
        color: inherit;
        background: none;
        border: none;
        padding: var(--spacing-sm) 3px var(--spacing-xs);
        margin: calc(-1 * var(--spacing-sm)) -3px calc(-1 * var(--spacing-xs));
        min-width: 26px;
        cursor: default;
        /* Every segment positioned, so a later one paints (and takes clicks) over the first
           segment's floor overlay below, which only claims the separator's dead space. */
        position: relative;
    }

    /* The focus ring sits inside the segment: `.path` clips at the edges the segment's hit area
       reaches, so the global ring (outside, offset 2px) lost its top and bottom. A flush-left
       segment (`~`) drops the 3px overhang that would put its left edge past the clip too. */
    .path-segment:focus-visible {
        outline-offset: -2px;
    }

    :global(html.increase-contrast) .path-segment:focus-visible {
        box-shadow: inset 0 0 0 4px var(--color-focus-ink);
    }

    /* A flush-left first segment can't center its text in the floor: a short one (`C:`, `~`)
       would sit indented with a gap before its separator. So its floor is an overlay that grows
       the hit area rightward, over the separator, and takes no layout room. */
    .path-segment:first-child {
        padding-inline-start: 0;
        margin-inline-start: 0;
        min-width: 0;
    }

    .path-segment:first-child::after {
        content: '';
        position: absolute;
        inset-block: 0;
        inset-inline-start: 0;
        width: max(100%, 26px);
    }

    .path-segment:hover {
        color: var(--color-text-primary);
    }

    /* Segments inside a `.git/...` portal pick up the dedicated git-portal
       token so the user can see at a glance they're "in history-land." */
    .git-portal {
        color: var(--color-git-portal-text);
    }

    /* Git-portal segments brighten to the bolder git-portal token on hover,
       keeping the "history-land" hue instead of jumping to the primary color. */
    .path-segment.git-portal:hover {
        color: var(--color-git-portal);
    }

    .path-sep {
        color: var(--color-text-tertiary);
    }
</style>
