<script lang="ts">
    /**
     * The author's toast: the theme file's name, its first problem, how many more Settings lists,
     * and the way back to the file. `theme-feedback.ts` raises it, updates it in place on every
     * save, and clears it on a clean one.
     */
    import type { Snippet } from 'svelte'
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatInteger } from '#lib/intl/number-format.js'
    import type { ThemeProblem } from '#lib/ipc/bindings.js'
    import ThemeProblemText from './ThemeProblemText.svelte'

    interface Props {
        toastId: string
        fileName: string
        problems: ThemeProblem[]
        /** Opens the file in the text editor; absent while the file is gone or renamed away. */
        onOpenFile?: () => void
        /** Opens Settings at the theme picker, whose status line lists every problem. */
        onShowAll: () => void
    }

    const { fileName, problems, onOpenFile, onShowAll }: Props = $props()

    const more = $derived(problems.length - 1)
</script>

{#snippet codeTag(children: Snippet)}<code class="theme-code">{@render children()}</code>{/snippet}

<div class="theme-toast">
    <p class="title">
        <Trans
            key="settings.theme.toast.title"
            params={{ count: problems.length, countText: formatInteger(problems.length), fileName }}
            snippets={{ code: codeTag }}
        />
    </p>
    {#if problems.length > 0}
        <p class="first"><ThemeProblemText problem={problems[0]} /></p>
    {/if}
    {#if more > 0}
        <p class="more">{tString('settings.theme.toast.more', { count: more, countText: formatInteger(more) })}</p>
    {/if}
    <ToastActions>
        {#if more > 0}
            <Button size="mini" variant="secondary" onclick={onShowAll}
                >{tString('settings.theme.toast.showAll')}</Button
            >
        {/if}
        {#if onOpenFile}
            <Button size="mini" variant="primary" onclick={onOpenFile}
                >{tString('settings.theme.toast.openFile')}</Button
            >
        {/if}
    </ToastActions>
</div>

<style>
    .theme-toast p {
        margin: 0;
        color: var(--color-text-primary);
    }

    .theme-toast .first,
    .theme-toast .more {
        margin-top: var(--spacing-xs);
    }

    .theme-toast .more {
        color: var(--color-text-secondary);
    }

    .theme-code {
        font-family: var(--font-mono);
        overflow-wrap: anywhere;
    }
</style>
