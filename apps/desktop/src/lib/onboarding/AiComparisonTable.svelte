<script lang="ts">
    /** What Cmdr does with AI and without it, side by side. Static but for the shortcut it names. */
    import type { Snippet } from 'svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import ShortcutChip from '#lib/ui/ShortcutChip.svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { commandHasShortcut } from '#lib/shortcuts/reactive-shortcuts.svelte.js'

    // Drives the "Select" comparison cell: when `selection.selectFiles` is unbound the
    // chip renders nothing, so we swap to a wording that names the action instead.
    const selectFilesBound = $derived(commandHasShortcut('selection.selectFiles'))
</script>

{#snippet code(children: Snippet)}<code>{@render children()}</code>{/snippet}
{#snippet chip(children: Snippet)}<ShortcutChip commandId="selection.selectFiles" clickable={false} />{@render children()}{/snippet}

<table class="comparison type-small">
    <thead>
        <tr>
            <!-- The row labels say what each row is, so a visible "Feature" heading over
                 them is noise. The header still EXISTS for screen readers, which announce
                 it with every cell in the column and would otherwise hear a blank. -->
            <th scope="col"><span class="sr-only">{tString('onboarding.stepAi.table.colFeature')}</span></th>
            <th scope="col">{tString('onboarding.stepAi.table.colWithout')}</th>
            <th scope="col" class="with-ai">
                <span class="with-ai-head">
                    <Icon name="sparkles" size={14} />
                    {tString('onboarding.stepAi.table.colWith')}
                </span>
            </th>
        </tr>
    </thead>
    <tbody>
        <tr>
            <th scope="row">
                <span class="row-head">
                    <span class="row-head-icon"><Icon name="search" size={14} aria-hidden="true" /></span>
                    {tString('onboarding.stepAi.table.rowSearch')}
                </span>
            </th>
            <td><Trans key="onboarding.stepAi.table.searchWithout" snippets={{ code }} /></td>
            <td class="with-ai">{tString('onboarding.stepAi.table.searchWith')}</td>
        </tr>
        <tr>
            <th scope="row">
                <span class="row-head">
                    <span class="row-head-icon"><Icon name="pencil" size={14} aria-hidden="true" /></span>
                    {tString('onboarding.stepAi.table.rowRename')}
                </span>
            </th>
            <td>{tString('onboarding.stepAi.table.renameWithout')}</td>
            <td class="with-ai">{tString('onboarding.stepAi.table.renameWith')}</td>
        </tr>
        <tr>
            <th scope="row">
                <span class="row-head">
                    <span class="row-head-icon"><Icon name="list-checks" size={14} aria-hidden="true" /></span>
                    {tString('onboarding.stepAi.table.rowSelect')}
                </span>
            </th>
            <td>
                <!-- The chip reads the real `selection.selectFiles` binding (bare `+`),
                     not a hardcoded combo. Non-clickable: this is onboarding prose, and
                     deep-linking to Settings mid-wizard would be jarring. Worded "the … key"
                     so a bare `+` doesn't read as a key separator. The chip renders nothing
                     when the command is unbound, so the sentence falls back to naming the
                     action instead of leaving a gap where the key would sit. -->
                {#if selectFilesBound}
                    <Trans key="onboarding.stepAi.table.selectWithoutBound" snippets={{ chip, code }} />
                {:else}
                    <Trans key="onboarding.stepAi.table.selectWithoutUnbound" snippets={{ code }} />
                {/if}
            </td>
            <td class="with-ai">{tString('onboarding.stepAi.table.selectWith')}</td>
        </tr>
    </tbody>
</table>

<style>
    .comparison {
        width: 100%;
        margin: 0 0 var(--spacing-lg);
        border-collapse: collapse;
    }

    .comparison th,
    .comparison td {
        padding: var(--spacing-sm) var(--spacing-md);
        text-align: left;
        vertical-align: top;
        border-bottom: 1px solid var(--color-border-subtle);
    }

    .comparison thead th {
        font-weight: var(--font-weight-semibold);
        color: var(--color-text-secondary);
        border-bottom: 1px solid var(--color-border);
    }

    .comparison tbody th {
        font-weight: var(--font-weight-medium);
        white-space: nowrap;
    }

    .comparison code {
        font-family: var(--font-mono);
        font-size: var(--font-size-xs); /* allowed-typography: monospace code chip */
        background: var(--color-bg-tertiary);
        padding: var(--spacing-xxs) var(--spacing-xs);
        border-radius: var(--radius-sm);
    }

    /* "With AI" is the column we want to draw the eye to: tint it with the accent, give the
       header an accent color and a sparkle. The code chips inside still read on the tint. */
    .comparison th.with-ai,
    .comparison td.with-ai {
        background: var(--color-accent-subtle);
    }

    .comparison thead th.with-ai {
        color: var(--color-accent-text);
    }

    .with-ai-head {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xxs);
    }

    /* The glyph carries the row's meaning at a glance; the label right after it is what
       actually names the row, so the icon stays decorative (`aria-hidden`) and one step
       quieter than the label it sits beside. */
    .row-head {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .row-head-icon {
        display: inline-flex;
        flex: none;
        color: var(--color-text-secondary);
    }
</style>
