<script lang="ts">
    /** One rename's "Why this name" cell: where the name came from, and the quote behind it. */
    import Icon from '#lib/ui/Icon.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatInteger } from '#lib/intl/number-format.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { evidenceSourceLabel } from './ask-cmdr-labels'
    import { coverageStrength } from './rename-evidence-coverage'
    import type { BulkRenameReviewRow } from './ask-cmdr-trigger.svelte'

    const { row }: { row: BulkRenameReviewRow } = $props()
</script>

<!-- Evidence and the text Cmdr read in the image are both untrusted text, so they render
     as plain text (Svelte escapes it), never `{@html}`. -->
<span class="why" class:is-blocked={row.blockedReason} data-evidence-source={row.evidence.source}>
    <span class="evidence-source type-caption">{evidenceSourceLabel(row.evidence.source)}</span>
    {#if row.coverage}
        {@const coverage = row.coverage}
        {@const strength = coverageStrength(coverage)}
        <!-- The quote inside the line it came from: a bare quote made a sliver of a page
             of OCR look as strong as a decisive match. -->
        <span class="evidence-detail"
            >{#if coverage.trimmedBefore}…{/if}{coverage.contextBefore}<mark>{coverage.matchedText}</mark
            >{coverage.contextAfter}{#if coverage.trimmedAfter}…{/if}</span
        >
        <span class="coverage type-hint" data-coverage={strength}>
            {#if strength === 'thin'}
                <!-- `role="img"`: the marker's meaning IS the icon, so its label can't
                     come from text content the way a badge's does. -->
                <span
                    class="coverage-warning focus-ring"
                    data-coverage-warning="thin"
                    role="img"
                    tabindex="0"
                    aria-label={tString('askCmdr.renameReview.coverageThin')}
                    use:tooltip={tString('askCmdr.renameReview.coverageThin')}
                    ><Icon name="triangle-alert" size={12} aria-hidden="true" /></span
                >
            {/if}
            {tString('askCmdr.renameReview.coverage', {
                matchedText: formatInteger(coverage.matchedChars),
                matched: coverage.matchedChars,
                totalText: formatInteger(coverage.deliveredChars),
                total: coverage.deliveredChars,
            })}
        </span>
    {:else if row.evidence.detail}
        <!-- A user-typed name carries no detail at all: the label above IS the whole
             answer. -->
        <span class="evidence-detail">{row.evidence.detail}</span>
    {/if}
</span>

<style>
    .why {
        display: block;
        padding-block: var(--spacing-xs);
        white-space: normal;
    }

    .is-blocked {
        color: var(--color-text-secondary);
    }

    /* Why this name: a quiet caption naming the source, then the quote or note under it.
       The caption is what keeps a metadata-only name from reading as content-derived. */
    .evidence-source {
        display: block;
    }

    /* A long quote wraps rather than stretching the column, and an unbroken string can't
       push out of the list. The backend caps the detail, so the four-line clamp is a floor
       against a squeezed column, not a routine truncation. */
    .evidence-detail {
        display: -webkit-box;
        margin-top: var(--spacing-xxs);
        overflow: hidden;
        -webkit-box-orient: vertical;
        -webkit-line-clamp: 4;
        line-clamp: 4;
    }

    /* The matched span, so the eye lands on the quote and reads the surrounding line as
       context rather than as part of it. */
    .evidence-detail mark {
        background: var(--color-accent-subtle);
        color: var(--color-text-primary);
        border-radius: var(--radius-sm);
        padding: 0 var(--spacing-xxs);
    }

    /* How much of the image's text the quote covers. A thin match takes the warning tone AND
       a marker, so it doesn't rely on color alone. */
    .coverage {
        display: flex;
        align-items: center;
        gap: var(--spacing-xxs);
        margin-top: var(--spacing-xxs);
    }

    .coverage[data-coverage='thin'] {
        color: var(--color-warning-text);
    }

    .coverage-warning {
        display: inline-flex;
        border-radius: var(--radius-sm);
    }
</style>
