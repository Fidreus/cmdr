<script lang="ts">
    /**
     * The status footer's top edge, with the disk-usage bar filling it where the pane reports a
     * total. Every pane with a footer renders this edge, so every footer is one height
     * (`app.css` `--pane-footer-*`).
     */
    import type { SpaceInfo } from '#lib/ipc/bindings.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { getFileSizeFormat } from '#lib/settings/reactive-settings.svelte.js'
    import { getUsageBar, formatBarTooltip, formatDiskSpaceStatus } from '../../disk-space-utils'

    interface Props {
        /** Whether this pane talks about disk space at all (`pane-footer.ts`, and not a disk image). */
        showsSpace: boolean
        /** The pane volume's space, or `null` while it's not fetched yet. */
        volumeSpace: SpaceInfo | null
        /** The phone-storage caveat for the tooltip, on MTP volumes only. */
        mtpSpaceHint: string | undefined
    }

    const { showsSpace, volumeSpace, mtpSpaceHint }: Props = $props()

    /** What to draw the disk-usage bar with, or `null` when there is no bar to draw. */
    const usageBar = $derived(volumeSpace ? getUsageBar(volumeSpace) : null)

    // ❗ The bar is a fill against a total, so it renders only where a total
    // exists. Storage with no ceiling (`usageBar === null`) shows the used
    // figure in `SelectionInfo` and no bar at all: an empty track
    // would read as "0% full", which is a claim nothing supports. A `null`
    // `volumeSpace` is the not-yet-fetched state and keeps the empty track.
    // Where no bar renders, the edge stays as a plain rule (decoration, no role).
    const showsUsageBar = $derived(showsSpace && (!volumeSpace || usageBar))
</script>

<div
    class="pane-footer-edge"
    data-pane-footer
    use:tooltip={showsUsageBar && volumeSpace
        ? { text: formatBarTooltip(volumeSpace, getFileSizeFormat(), mtpSpaceHint) }
        : ''}
>
    {#if showsUsageBar}
    <div
        class="disk-usage-bar"
        role="meter"
        aria-label={tString('fileExplorer.pane.diskUsageAriaLabel')}
        aria-valuenow={usageBar?.usedPercent ?? 0}
        aria-valuetext={volumeSpace ? formatDiskSpaceStatus(volumeSpace, getFileSizeFormat()) : undefined}
        aria-valuemin={0}
        aria-valuemax={100}
    >
        {#if usageBar}
            <div
                class="disk-usage-fill"
                style:width="{usageBar.usedPercent}%"
                style:background-color="var({usageBar.cssVar})"
            ></div>
        {/if}
    </div>
    {/if}
</div>

<style>
    /* The bar fills the footer's top edge (`.pane-footer-edge`, `app-file-list.css`), its
       track color over the edge's plain rule. */
    .disk-usage-bar {
        height: 100%;
        background-color: var(--color-disk-track);
    }

    .disk-usage-fill {
        height: 100%;
        transition: none;
        pointer-events: none;
        border-radius: 0 var(--radius-xs) var(--radius-xs) 0;
    }
</style>
