<script lang="ts">
    import Icon from '#lib/ui/Icon.svelte'
    import {
        getOverlayVisible,
        getOverlayX,
        getOverlayY,
        getOverlayFileInfos,
        getOverlayTotalCount,
        getOverlayTargetName,
        getOverlayOperation,
        getOverlayCanDrop,
        buildOverlayNameLines,
        formatActionLine,
        placeOverlay,
    } from './drag-overlay.svelte.js'

    let width = $state(0)
    let height = $state(0)
    let viewportWidth = $state(0)
    let viewportHeight = $state(0)

    const visible = $derived(getOverlayVisible())
    const x = $derived(getOverlayX())
    const y = $derived(getOverlayY())
    const fileInfos = $derived(getOverlayFileInfos())
    const totalCount = $derived(getOverlayTotalCount())
    const targetName = $derived(getOverlayTargetName())
    const operation = $derived(getOverlayOperation())
    const canDrop = $derived(getOverlayCanDrop())

    const nameLines = $derived(buildOverlayNameLines(fileInfos, totalCount))
    const place = $derived(
        placeOverlay({
            cursor: { x, y },
            size: { width, height },
            viewport: { width: viewportWidth, height: viewportHeight },
        }),
    )
    const actionLine = $derived(formatActionLine(operation, targetName, canDrop))
</script>

<svelte:window bind:innerWidth={viewportWidth} bind:innerHeight={viewportHeight} />

{#if visible}
    <div
        class="drag-overlay"
        class:cannot-drop={!canDrop}
        style="left: {String(place.left)}px; top: {String(place.top)}px;"
        bind:offsetWidth={width}
        bind:offsetHeight={height}
        aria-hidden="true"
    >
        <div class="name-list">
            {#each nameLines as line, i (i)}
                <div class="name-line" class:is-summary={line.isSummary}>
                    {#if !line.isSummary}
                        {#if line.iconUrl}
                            <img class="name-icon" src={line.iconUrl} alt="" width="12" height="12" />
                        {:else}
                            <span class="name-icon-emoji"><Icon name={line.isDirectory ? 'folder' : 'file'} size={12} aria-hidden="true" /></span>
                        {/if}
                    {/if}
                    <span class="name-text">{line.text}</span>
                </div>
            {/each}
        </div>
        <div class="action-line" class:is-warning={!canDrop}>
            {actionLine}
        </div>
    </div>
{/if}

<style>
    .drag-overlay {
        position: fixed;
        z-index: var(--z-notification);
        pointer-events: none;
        /* Its own width, ❌ never what's left of the window: near the right edge it would wrap and shrink. */
        width: max-content;
        max-width: 320px;
        padding: var(--spacing-md) var(--spacing-md);
        border-radius: var(--radius-lg);
        background: color-mix(in srgb, var(--color-drag-overlay-bg), transparent 10%);
        color: color-mix(in srgb, white, transparent 8%);
        font-family: var(--font-system), sans-serif;
        font-size: var(--font-size-xs); /* allowed-typography: forced-dark drag overlay on its own palette */
        line-height: var(--font-line-height-prose);
        backdrop-filter: blur(8px);
        /* Fade edges via CSS mask-image */
        mask-image: linear-gradient(to bottom, transparent 0%, black 8px, black calc(100% - 8px), transparent 100%);
    }

    /* A refusal steps the names back and leaves its own line bright: that line is the one to read.
       ❌ Never an `opacity` on the whole label, which took the text under 2:1. */
    .drag-overlay.cannot-drop .name-list {
        color: color-mix(in srgb, white, transparent 45%);
    }

    /* When the OS asks for reduced transparency, drop the blur and go fully
       opaque so the label reads against any background. */
    :global(html.reduce-transparency) .drag-overlay {
        background: var(--color-drag-overlay-bg);
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
    }

    .name-list {
        max-height: 340px;
        overflow: hidden;
    }

    .name-line {
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        padding: 1px 0;
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .name-icon {
        width: 12px;
        height: 12px;
        object-fit: contain;
        flex-shrink: 0;
    }

    .name-icon-emoji {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 12px;
        flex-shrink: 0;
    }

    .name-text {
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .is-summary {
        color: color-mix(in srgb, white, transparent 45%);
        font-style: italic;
    }

    .action-line {
        margin-top: var(--spacing-sm);
        padding-top: var(--spacing-sm);
        border-top: 1px solid color-mix(in srgb, white, transparent 85%);
        font-weight: var(--font-weight-medium);
        /* stylelint-disable-next-line declaration-property-value-disallowed-list -- forced-dark bg */
        color: var(--color-accent);
    }

    .action-line.is-warning {
        color: color-mix(in srgb, white, transparent 15%);
    }
</style>
