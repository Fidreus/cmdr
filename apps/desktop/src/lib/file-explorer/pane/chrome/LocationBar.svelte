<script lang="ts">
    /**
     * The pane's location bar: the volume button, the path's clickable segments (fitted to the
     * bar's width), a share list's account chip or the Servers list's row menu, and the repo chip.
     *
     * It owns its DOM and the path's display pipeline (display path → segments → click targets →
     * width fit) and writes no pane state: every action goes out through a callback, and FilePane
     * reaches the menus and the focus entry through the `LocationBarAPI` exports.
     */
    import type { FileEntry } from '../../types'
    import type { VolumeChangePayload, VolumeBreadcrumbAPI, RowMenuHostAPI } from '../types'
    import type { VolumeKind } from '../volume/volume-capabilities'
    import type { RepoInfo } from '../../git/git-store.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { shownSeparator } from '#lib/path/grammar.js'
    import VolumeBreadcrumb from '../../navigation/VolumeBreadcrumb.svelte'
    import { splitPathSegments } from '../../navigation/path-segments'
    import { hasSeparatorBefore } from '../../navigation/breadcrumb-fit'
    import { createBreadcrumbFit } from '../../navigation/breadcrumb-fit-observer.svelte'
    import { enrichBreadcrumbSegments } from '../../navigation/breadcrumb-navigation'
    import RepoChip from '../../git/RepoChip.svelte'
    import ShareListAccountChip from '../../network/ShareListAccountChip.svelte'
    import ServersListRowMenu from '../../network/ServersListRowMenu.svelte'
    import { breadcrumbDisplayPath } from './breadcrumb-bar'
    import { focusPaneChrome } from './pane-chrome'

    interface Props {
        paneId: 'left' | 'right'
        volumeId: string
        /** The pane volume's mount point, or `/` for the root volume. */
        volumePath: string
        currentPath: string
        /** The user's home dir, or `''` before it resolves on mount. */
        userHomePath: string
        /** The volume the pane is on (`navigation/pane-volume-state.svelte.ts`). */
        containingVolumeId: string | null
        kind: VolumeKind
        /** The snapshot's friendly label, on a search-results pane. */
        searchLabel: string | undefined
        /** The repo the pane stands in, when the repo chip shows. */
        repoChipInfo: RepoInfo | null
        onVolumeChange: (change: VolumeChangePayload) => void
        onSwitchPane: () => void
        onContextMenu: (event: MouseEvent) => void
        onSegmentClick: (target: string) => void
        /** A share list's account chip signed in or out, so the list lists again. */
        onListed: () => void
        /** A share list's or the Servers list's row menu opened a row. */
        onOpenRow: (entry: FileEntry) => void
    }

    const {
        paneId,
        volumeId,
        volumePath,
        currentPath,
        userHomePath,
        containingVolumeId,
        kind,
        searchLabel,
        repoChipInfo,
        onVolumeChange,
        onSwitchPane,
        onContextMenu,
        onSegmentClick,
        onListed,
        onOpenRow,
    }: Props = $props()

    let headerEl: HTMLElement | undefined = $state()
    let volumeBreadcrumbRef: VolumeBreadcrumbAPI | undefined = $state()
    let rowMenuHostRef: RowMenuHostAPI | undefined = $state()

    const isSearchResultsView = $derived(kind === 'search-results')

    // The path shown after the volume name (`~`-folded, volume-relative, MTP
    // form, or the snapshot label). Pure derivation in `breadcrumb-bar.ts`.
    const breadcrumbDisplayPathValue = $derived(
        breadcrumbDisplayPath({
            currentPath,
            volumeId,
            volumePath,
            userHomePath,
            isSearchResultsView,
            searchLabel,
        }),
    )

    // Segmented form of the breadcrumb path so we can color anything inside
    // a `.git/...` portal with the git-portal token. Pure derivation; the
    // helper is unit-tested in `path-segments.test.ts`.
    //
    // For search-results panes the displayPath is the snapshot label
    // (e.g. `*.pdf` or `/some/regex/`), not a real filesystem path. We render
    // it as a single segment so a regex label containing `/` doesn't get
    // broken up into path-style segments with separator glyphs.
    const breadcrumbSegments = $derived(
        isSearchResultsView
            ? [{ text: breadcrumbDisplayPathValue, gitPortal: false }]
            : splitPathSegments(breadcrumbDisplayPathValue),
    )

    // Each segment enriched with a navigation `target` (null when not clickable)
    // and a friendly `displayPath` for the tooltip. Clicking a clickable segment
    // navigates to that ancestor via the normal pane nav (history + errors).
    // Pure logic lives in `breadcrumb-navigation.ts` (unit-tested).
    const clickableBreadcrumbSegments = $derived(
        enrichBreadcrumbSegments(breadcrumbSegments, {
            volumeId,
            volumePath,
            currentPath,
            userHomePath,
            isSearchResults: isSearchResultsView,
        }),
    )

    // What sits between the names: `\` for a Windows local path, `/` everywhere else.
    const breadcrumbSeparator = $derived(shownSeparator(currentPath))

    // The path fitted into the bar's width: a segment that doesn't fit shows its start and end
    // around a middle `…` (`breadcrumb-fit.ts`, unit-tested), so no segment drops off the end.
    const breadcrumbFit = createBreadcrumbFit(() => clickableBreadcrumbSegments.map((seg) => seg.text))

    const noteAccountMenu = (change: { open: boolean; close: () => void }): void => {
        volumeBreadcrumbRef?.noteAccountMenu(change)
    }

    export function toggleVolumeChooser(): void {
        volumeBreadcrumbRef?.toggleVolumeChooser()
    }

    export function openVolumeChooser(): void {
        volumeBreadcrumbRef?.openVolumeChooser()
    }

    export function toggleFavoritesMenu(): void {
        volumeBreadcrumbRef?.toggleFavoritesMenu()
    }

    export function isHeaderMenuOpen(): boolean {
        return volumeBreadcrumbRef?.isHeaderMenuOpen() ?? false
    }

    export function closeHeaderMenu(): void {
        volumeBreadcrumbRef?.closeHeaderMenu()
    }

    /** Opens a share list's or the Servers list's row menu; a no-op on any other kind. */
    export function openRowMenu(entry: FileEntry, anchor: { x: number; y: number } | null | undefined): void {
        void rowMenuHostRef?.openRowMenu(entry, anchor)
    }

    /** Focuses the bar's first control (the volume button); false before it mounts. */
    export function focusControls(): boolean {
        return headerEl ? focusPaneChrome(headerEl) : false
    }
</script>

<!-- Pane chrome: ←/→ walk its controls, Escape goes back to the list (`pane-chrome.ts`). The
     toolbar itself takes no focus; its controls do. -->
<!-- svelte-ignore a11y_interactive_supports_focus -->
<div
    class="header type-small"
    bind:this={headerEl}
    oncontextmenu={onContextMenu}
    role="toolbar"
    aria-label={tString('fileExplorer.pane.locationBarAriaLabel')}
    data-pane-chrome
>
    <VolumeBreadcrumb
        bind:this={volumeBreadcrumbRef}
        {paneId}
        {volumeId}
        {currentPath}
        {containingVolumeId}
        {onVolumeChange}
        {onSwitchPane}
    />
    <!-- A middle-truncated segment shows its short form and speaks its full name. -->
    <span class="path" use:breadcrumbFit.observe>{#each clickableBreadcrumbSegments as seg, i (i)}{@const shown = breadcrumbFit.shown[i] ?? seg.text}{#if hasSeparatorBefore(i, seg.text)}<span class="path-sep">{breadcrumbSeparator}</span>{/if}{#if seg.target !== null}<button
                type="button"
                class="path-segment"
                class:git-portal={seg.gitPortal}
                use:tooltip={tString('fileExplorer.breadcrumb.navigateTooltip', { path: seg.displayPath })}
                onclick={() => { onSegmentClick(seg.target as string); }}
            >{#if shown === seg.text}{seg.text}{:else}<span aria-hidden="true">{shown}</span><span class="sr-only">{seg.text}</span>{/if}</button>{:else}<span class:git-portal={seg.gitPortal} use:tooltip={shown === seg.text ? '' : seg.text}>{#if shown === seg.text}{seg.text}{:else}<span aria-hidden="true">{shown}</span><span class="sr-only">{seg.text}</span>{/if}</span>{/if}{/each}</span>
    {#if kind === 'share-list'}
        <ShareListAccountChip bind:this={rowMenuHostRef} path={currentPath} {onListed} onOpenChange={noteAccountMenu} onOpenShare={onOpenRow} />
    {:else if kind === 'network'}
        <ServersListRowMenu bind:this={rowMenuHostRef} onOpenChange={noteAccountMenu} {onOpenRow} />
    {/if}
    {#if repoChipInfo}
        <RepoChip info={repoChipInfo} />
    {/if}
</div>

<style>
    .header {
        /* Generous above, tighter below: the strip reads as its own band without
           drifting away from the column header it sits on. Horizontal stays
           `--spacing-sm`, matching the list gutter. */
        padding: var(--spacing-sm) var(--spacing-sm) var(--spacing-xs);
        background-color: var(--color-bg-secondary);
        white-space: nowrap;
        display: flex;
        align-items: center;
    }

    /* The header's vertical padding, moved inside `.path` (padding in, equal negative margin
       out, so nothing moves): `overflow: hidden` clips at the padding box, and the segments'
       hit areas below need that room to reach the header's full height. */
    .path {
        font-family: var(--font-system) sans-serif;
        color: var(--color-text-secondary);
        /* No `text-overflow: ellipsis`: an overflowing path rests scrolled to its end (the folder
           you're in), and WebKit elides the line at the box's unscrolled edge, painting nothing
           past it. The fit's own `…` already marks every shortened segment. */
        overflow: hidden;
        flex: 1;
        min-width: 0;
        padding: var(--spacing-sm) 0 var(--spacing-xs);
        margin: calc(-1 * var(--spacing-sm)) 0 calc(-1 * var(--spacing-xs));
    }

    /* Clickable ancestor segments: bare inline buttons (no chrome), inheriting
       the breadcrumb's color, brightening to the primary text color on hover so
       the click affordance is visible. Cursor stays the app-wide default (only
       `LinkButton` opts into a pointer).
       The click target is bigger than the text (WCAG 2.5.8): padding grows it to the header's
       full height and 3px into the `/` on each side, and the equal negative margin keeps the
       layout byte-identical. The floor only reaches names up to about three letters, whose
       text it centers; `SEGMENT_MIN_HIT_WIDTH_PX` in `breadcrumb-fit.ts` has the number's why,
       and the fit reserves its room. */
    .path :global(.path-segment) {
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
    .path :global(.path-segment:focus-visible) {
        outline-offset: -2px;
    }

    :global(html.increase-contrast) .path :global(.path-segment:focus-visible) {
        box-shadow: inset 0 0 0 4px var(--color-focus-ink);
    }

    /* A flush-left first segment can't center its text in the floor: a short one (`C:`, `~`)
       would sit indented with a gap before its separator. So its floor is an overlay that grows
       the hit area rightward, over the separator, and takes no layout room. */
    .path :global(.path-segment:first-child) {
        padding-inline-start: 0;
        margin-inline-start: 0;
        min-width: 0;
    }

    .path :global(.path-segment:first-child::after) {
        content: '';
        position: absolute;
        inset-block: 0;
        inset-inline-start: 0;
        width: max(100%, 26px);
    }

    .path :global(.path-segment:hover) {
        color: var(--color-text-primary);
    }

    /* Segments inside a `.git/...` portal pick up the dedicated git-portal
       token so the user can see at a glance they're "in history-land." */
    .path :global(.git-portal) {
        color: var(--color-git-portal-text);
    }

    /* Git-portal segments brighten to the bolder git-portal token on hover,
       keeping the "history-land" hue instead of jumping to the primary color. */
    .path :global(.path-segment.git-portal:hover) {
        color: var(--color-git-portal);
    }

    .path :global(.path-sep) {
        color: var(--color-text-tertiary);
    }
</style>
