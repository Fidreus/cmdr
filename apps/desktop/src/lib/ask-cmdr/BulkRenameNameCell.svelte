<script lang="ts">
    /**
     * One rename's "New name" cell: the editable name, and the badges that say what to look at
     * before allowing it. The dialog owns the drafts and the commit.
     */
    import TextInput from '#lib/ui/TextInput.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { nameProvenance } from './rename-name-provenance'
    import type { BulkRenameReviewRow } from './ask-cmdr-trigger.svelte'

    interface Props {
        row: BulkRenameReviewRow
        /** What the field shows: the draft being typed, or the stored name. */
        value: string
        oninput: (event: Event) => void
        onkeydown: (event: KeyboardEvent) => void
        onblur: () => void
    }

    const { row, value, oninput, onkeydown, onblur }: Props = $props()

    const hasBadges = $derived(row.warnings.includes('extensionChanged') ||
        row.warnings.includes('cycle') ||
        row.warnings.includes('notPortable') ||
        row.blockedReason === 'targetExists' ||
        row.blockedReason === 'sourceMissing' ||
        row.blockedReason === 'nameNotAllowed')
    const provenance = $derived(nameProvenance(row))
    const keptName = $derived(provenance === 'nameKept')
    const provenanceLabel = $derived(keptName
        ? tString('askCmdr.renameReview.nameKeptTooltip')
        : tString('askCmdr.renameReview.nothingReadTooltip'))
</script>

<span class="name" class:is-blocked={row.blockedReason}>
    <!-- Editable, so a wrong name can be corrected in place instead of abandoned. The
         value is one-way from the server: the field is the edit buffer, and a commit
         puts back whatever the backend accepted. -->
    <TextInput
        variant="chromeless"
        radius="sm"
        spellcheck="false"
        autocomplete="off"
        data-row-id={row.rowId}
        {value}
        invalid={row.nameRejected}
        ariaLabel={tString('askCmdr.renameReview.editName', { name: row.sourceName })}
        {oninput}
        {onkeydown}
        {onblur}
    />
    {#if row.nameRejected}
        <small class="rejected type-small" role="status">{tString('askCmdr.renameReview.nameRejected')}</small>
    {/if}
    {#if provenance === 'nothingRead' || provenance === 'nameKept'}
        <!-- Scannable per row, not only inferable from the evidence column: this is the
             state the "keep a neutral name" path lands in, and it must keep saying
             nothing inside the file was read. -->
        <span class="badges">
            <span
                class="quiet-badge focus-ring type-small"
                data-name-provenance={provenance}
                tabindex="0"
                aria-label={provenanceLabel}
                use:tooltip={provenanceLabel}
                >{keptName
                    ? tString('askCmdr.renameReview.nameKeptBadge')
                    : tString('askCmdr.renameReview.nothingReadBadge')}</span
            >
        </span>
    {/if}
    {#if hasBadges}
        <span class="badges">
            {#if row.warnings.includes('extensionChanged')}
                <span
                    class="warning-badge type-small"
                    data-rename-warning="extensionChanged"
                    tabindex="0"
                    aria-label={tString('askCmdr.renameReview.extensionTooltip')}
                    use:tooltip={tString('askCmdr.renameReview.extensionTooltip')}
                    >{tString('askCmdr.renameReview.extensionBadge')}</span
                >
            {/if}
            {#if row.warnings.includes('cycle')}
                <span
                    class="warning-badge type-small"
                    data-rename-warning="cycle"
                    tabindex="0"
                    aria-label={tString('askCmdr.renameReview.cycleTooltip')}
                    use:tooltip={tString('askCmdr.renameReview.cycleTooltip')}
                    >{tString('askCmdr.renameReview.cycleBadge')}</span
                >
            {/if}
            {#if row.warnings.includes('notPortable')}
                <span
                    class="warning-badge type-small"
                    data-rename-warning="notPortable"
                    tabindex="0"
                    aria-label={tString('askCmdr.renameReview.notPortableTooltip')}
                    use:tooltip={tString('askCmdr.renameReview.notPortableTooltip')}
                    >{tString('askCmdr.renameReview.notPortableBadge')}</span
                >
            {/if}
            {#if row.blockedReason === 'nameNotAllowed'}
                <span
                    class="danger-badge type-small"
                    data-warning="name-not-allowed"
                    tabindex="0"
                    aria-label={tString('askCmdr.renameReview.nameNotAllowedTooltip')}
                    use:tooltip={tString('askCmdr.renameReview.nameNotAllowedTooltip')}
                    >{tString('askCmdr.renameReview.nameNotAllowedBadge')}</span
                >
            {/if}
            {#if row.blockedReason === 'targetExists'}
                <span
                    class="danger-badge type-small"
                    data-warning="overwrite"
                    tabindex="0"
                    aria-label={tString('askCmdr.renameReview.overwriteTooltip')}
                    use:tooltip={tString('askCmdr.renameReview.overwriteTooltip')}
                    >{tString('askCmdr.renameReview.overwriteBadge')}</span
                >
            {/if}
            {#if row.blockedReason === 'sourceMissing'}
                <span
                    class="danger-badge type-small"
                    data-warning="source-missing"
                    tabindex="0"
                    aria-label={tString('askCmdr.renameReview.sourceMissingTooltip')}
                    use:tooltip={tString('askCmdr.renameReview.sourceMissingTooltip')}
                    >{tString('askCmdr.renameReview.sourceMissingBadge')}</span
                >
            {/if}
        </span>
    {/if}
    {#if row.blockedReason}
        <small class="type-small">{tString('askCmdr.renameReview.blocked')}</small>
    {/if}
</span>

<style>
    /* The proposed name is a field, not a label: correcting a wrong name in place is the point.
       `chromeless` keeps 50 rows from reading as a form; the primitive owns the rest. */
    .name {
        display: block;
        padding-block: var(--spacing-xs);
        white-space: normal;
    }

    .is-blocked {
        color: var(--color-text-secondary);
    }

    .name :global(.text-field) {
        width: 100%;
    }

    .rejected {
        color: var(--color-error-text);
    }

    .name .badges {
        display: flex;
        flex-wrap: wrap;
        gap: var(--spacing-xs);
        margin-top: var(--spacing-xs);
    }

    small {
        display: block;
        margin-top: var(--spacing-xxs);
    }

    .warning-badge,
    .danger-badge,
    .quiet-badge {
        display: inline-flex;
        width: fit-content;
        padding: 0 var(--spacing-xs);
        border-radius: var(--radius-sm);
        white-space: nowrap;
    }

    /* "Nothing was read inside this file" is a limit to notice, not a problem to fix, so it
       takes the quiet tone rather than the warning one. It still says so on every such row. */
    .quiet-badge {
        color: var(--color-text-secondary);
        background: var(--color-bg-tertiary);
    }

    .warning-badge {
        color: var(--color-warning-text);
        background: var(--color-warning-bg);
    }

    .danger-badge {
        color: var(--color-error-text);
        background: var(--color-error-bg);
    }
</style>
