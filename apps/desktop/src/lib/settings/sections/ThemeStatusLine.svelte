<script lang="ts">
    /**
     * The quiet status line under the "Theme" row: every problem with the active theme, with its
     * line and column, worded by `ThemeProblemText` (Rust's closed enum and the frontend's own
     * union alike); "no problems" for a clean theme file; and the one-mode note. A polite live
     * region, so a screen reader hears each save's verdict without moving focus.
     *
     * Problems are data from the user's file: they render as text, ❌ never `{@html}`.
     */
    import type { Snippet } from 'svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatInteger } from '#lib/intl/number-format.js'
    import type { ActiveTheme, ThemeProblem } from '#lib/ipc/bindings.js'
    import ThemeProblemText from '#lib/theme/ThemeProblemText.svelte'
    import {
        isInformational,
        missingMode,
        problemsOf,
        selectedFileName,
        type AnyThemeProblem,
        type FrontendThemeProblem,
    } from '#lib/theme/theme-problems.js'

    interface Props {
        /** Rust's latest answer, or `null` before it lands. */
        theme: ActiveTheme | null
        /** The frontend's own problems with this theme (fonts, contrast). */
        notes: FrontendThemeProblem[]
        /** The theme list's problems (`TooManyFiles`). */
        listProblems: ThemeProblem[]
    }

    const { theme, notes, listProblems }: Props = $props()

    const fileName = $derived(theme ? selectedFileName(theme.selection) : null)
    const problems = $derived<AnyThemeProblem[]>(theme ? [...problemsOf(theme), ...notes, ...listProblems] : listProblems)
    const missing = $derived(theme ? missingMode(theme) : null)
    // A reserved-key note lists, but isn't a thing to fix: a file with only notes still reads clean.
    const toFix = $derived(problems.filter((problem) => !isInformational(problem)).length)
    const clean = $derived(fileName !== null && toFix === 0)
    // The live region stays mounted while empty, so its first words are announced.
    const empty = $derived(!clean && problems.length === 0 && missing === null)
</script>

{#snippet codeTag(children: Snippet)}<code class="theme-code">{@render children()}</code>{/snippet}

<div class="theme-status type-caption" class:empty role="status" data-testid="theme-status">
    {#if clean && fileName !== null}
        <p><Trans key="settings.theme.status.clean" params={{ fileName }} snippets={{ code: codeTag }} /></p>
    {/if}
    {#if problems.length > 0}
        {#if fileName !== null && toFix > 0}
            <p>
                <Trans
                    key="settings.theme.status.problemCount"
                    params={{ count: toFix, countText: formatInteger(toFix), fileName }}
                    snippets={{ code: codeTag }}
                />
            </p>
        {/if}
        <ul>
            {#each problems as problem, i (i)}
                <li><ThemeProblemText {problem} /></li>
            {/each}
        </ul>
    {/if}
    {#if missing !== null}
        <p>{tString('settings.theme.status.oneMode', { missing })}</p>
    {/if}
</div>

<style>
    .theme-status {
        color: var(--color-text-secondary);
        padding-bottom: var(--spacing-sm);
    }

    .theme-status.empty {
        padding-bottom: 0;
    }

    .theme-status p {
        margin: 0 0 var(--spacing-xxs);
    }

    .theme-status ul {
        margin: 0;
        padding-left: var(--spacing-md);
    }

    .theme-status li {
        margin-bottom: var(--spacing-xxs);
    }

    .theme-code {
        font-family: var(--font-mono);
        overflow-wrap: anywhere;
    }
</style>
