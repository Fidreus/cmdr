<script lang="ts">
    import ShortcutChip from '#lib/ui/ShortcutChip.svelte'
    import Spinner from '#lib/ui/Spinner.svelte'
    import ProgressBar from '#lib/ui/ProgressBar.svelte'
    import { sizeDisplayText } from '#lib/ui/size-display.js'
    import { formatInteger } from '#lib/intl/number-format.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import Trans from '#lib/intl/Trans.svelte'
    import type { ListingPhase } from '#lib/ipc/bindings.js'
    import type { Snippet } from 'svelte'
    import { waitRevealStyle } from '#lib/ui/wait-reveal.js'
    import { createMetadataEta } from '#lib/ui/metadata-eta.js'
    import { formatDuration, seconds } from '#lib/units/index.js'

    interface Props {
        openingFolder?: boolean
        loadedCount?: number
        /** Work the listing does before its first entry, with its own measure (a backup's index load). */
        phase?: ListingPhase | null
        finalizingCount?: number
        showCancelHint?: boolean
        /**
         * How far into its wait this view mounts (the pane's cover mounts it at
         * `LISTING_LOADING_DELAY_MS`), so it still appears `WAIT_REVEAL_AFTER_MS` after the wait
         * began (`wait-reveal.ts`). `0`: it mounts as the wait starts (app startup).
         */
        mountedAfterMs?: number
    }

    const {
        openingFolder = false,
        loadedCount,
        phase = null,
        finalizingCount,
        showCancelHint = false,
        mountedAfterMs = 0,
    }: Props = $props()

    const formatNumber = formatInteger

    /**
     * "48 MB of 312 MB", in the live rounded form a readout that moves several times a second uses.
     * An unpack whose outer archive records no size counts up alone ("48 MB").
     */
    function amountText(p: ListingPhase): string {
        // Reading tags draws its own "Loading metadata…" branch (`metadataAmountText`); no byte readout here.
        if (p.kind === 'readingTags') return ''
        const doneText = sizeDisplayText(p.doneBytes, true)
        if (p.kind === 'loadingIndex') {
            return tString('ui.loadingIcon.backupIndexAmount', { doneText, totalText: sizeDisplayText(p.totalBytes, true) })
        }
        if (p.totalBytes === null) return doneText
        return tString('ui.loadingIcon.unpackingAmount', { doneText, totalText: sizeDisplayText(p.totalBytes, true) })
    }
    const phaseAmountText = $derived(phase ? amountText(phase) : '')
    // An unpack of unknown size (a lone `.gz`) gets a busy bar: an empty one under a climbing
    // count reads as stuck. An index with nothing to read has no fraction; an empty bar beats NaN.
    const phaseFraction = $derived.by(() => {
        if (!phase) return 0
        if (phase.kind === 'readingTags') return phase.total ? phase.done / phase.total : null
        if (phase.kind === 'unpackingArchive' && phase.totalBytes === null) return null
        return phase.totalBytes ? phase.doneBytes / phase.totalBytes : 0
    })

    // "Loading metadata…": a pane sorted by tags reads every row's tags before it shows its list. It
    // arrives after `listing-read-complete` on a first load, so it wins over "finalizing" below.
    const readingTags = $derived(phase?.kind === 'readingTags' ? phase : null)
    const metadataEta = createMetadataEta()
    let metadataEtaSeconds = $state<number | null>(null)
    $effect(() => {
        if (readingTags === null) {
            metadataEta.reset()
            metadataEtaSeconds = null
        } else {
            metadataEtaSeconds = metadataEta.push(readingTags.done, readingTags.total).etaSeconds
        }
    })
    const metadataAmountText = $derived(
        readingTags && readingTags.total > 0
            ? tString('ui.loadingIcon.metadataAmount', {
                  doneText: formatNumber(readingTags.done),
                  totalText: formatNumber(readingTags.total),
              })
            : '',
    )
    const metadataEtaText = $derived(
        metadataEtaSeconds === null
            ? null
            : tString('fileOperations.transferProgress.etaRemaining', {
                  duration: formatDuration(seconds(metadataEtaSeconds)),
              }),
    )
</script>

{#snippet escKeyChip(children: Snippet)}<ShortcutChip key="Esc" />{@render children()}{/snippet}

<div class="loading-container wait-reveal" style={waitRevealStyle(mountedAfterMs)}>
    <Spinner size="lg" />
    {#if readingTags}
        <!-- Polite live region holding only the label, which changes once per wait: the count and ETA
             tick many times a second and live in the progress bar's value text, so a screen reader
             says "Loading metadata…" once and the numbers on request. -->
        <div class="loading-text type-description" role="status" aria-live="polite">
            {tString('ui.loadingIcon.loadingMetadata')}
        </div>
        <div class="phase-bar">
            <ProgressBar
                value={phaseFraction}
                ariaLabel={tString('ui.loadingIcon.metadataAria')}
                ariaValuetext={[metadataAmountText, metadataEtaText].filter(Boolean).join(', ') || undefined}
            />
        </div>
        {#if metadataAmountText !== '' || metadataEtaText !== null}
            <div class="metadata-readout type-fine-print">
                {#if metadataAmountText !== ''}<span>{metadataAmountText}</span>{/if}
                {#if metadataEtaText !== null}
                    {#if metadataAmountText !== ''}<span class="readout-sep" aria-hidden="true">·</span>{/if}
                    <span>{metadataEtaText}</span>
                {/if}
            </div>
        {/if}
    {:else if finalizingCount !== undefined}
        <div class="loading-text type-description">
            {tString('ui.loadingIcon.finalizing', { countText: formatNumber(finalizingCount), count: finalizingCount })}
        </div>
    {:else if phase?.kind === 'unpackingArchive'}
        <div class="loading-text type-description">{tString('ui.loadingIcon.unpackingArchive', { amountText: phaseAmountText })}</div>
        <div class="phase-bar">
            <ProgressBar
                value={phaseFraction}
                ariaLabel={tString('ui.loadingIcon.unpackingArchiveAria')}
                ariaValuetext={phaseAmountText}
            />
        </div>
    {:else if phase}
        <div class="loading-text type-description">{tString('ui.loadingIcon.loadingBackupIndex', { amountText: phaseAmountText })}</div>
        <div class="phase-bar">
            <ProgressBar
                value={phaseFraction}
                ariaLabel={tString('ui.loadingIcon.backupIndexAria')}
                ariaValuetext={phaseAmountText}
            />
        </div>
    {:else if loadedCount !== undefined}
        <div class="loading-text type-description">
            {tString('ui.loadingIcon.loaded', { countText: formatNumber(loadedCount), count: loadedCount })}
        </div>
    {:else if openingFolder}
        <div class="loading-text type-description">{tString('ui.loadingIcon.openingFolder')}</div>
    {:else}
        <div class="loading-text type-description">{tString('ui.loadingIcon.loading')}</div>
    {/if}
    {#if showCancelHint}
        <div class="cancel-hint type-hint">
            <Trans key="ui.loadingIcon.cancelHint" snippets={{ key: escKeyChip }} />
        </div>
    {/if}
</div>

<style>
    .loading-container {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: var(--spacing-lg);
        width: 100%;
        height: 100%;
    }

    /* The bar is `flex: 1` inside a row; this row gives it a readable width under the text. */
    .phase-bar {
        display: flex;
        width: min(320px, 80%);
    }

    .metadata-readout {
        display: flex;
        gap: var(--spacing-xs);
        font-variant-numeric: tabular-nums;
    }

    .readout-sep {
        color: var(--color-text-quiet);
    }

    .cancel-hint {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xxs);
    }
</style>
