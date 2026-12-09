<script lang="ts">
    /**
     * One theme problem, worded: "Line 12, column 5:" when it has a place in the file, then the
     * sentence. Keys and values from the user's file are params, so they render as text inside
     * `<code>` (`<Trans>` never takes HTML). The status line and the toast both render through this.
     */
    import type { Snippet } from 'svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { AnyThemeProblem } from './theme-problems'
    import { positionParams, problemMessage } from './theme-problem-copy'

    interface Props {
        problem: AnyThemeProblem
    }

    const { problem }: Props = $props()

    const message = $derived(problemMessage(problem))
    const position = $derived(positionParams(problem.at))
</script>

{#snippet codeTag(children: Snippet)}<code class="theme-code">{@render children()}</code>{/snippet}

<!-- eslint-disable svelte/no-useless-mustaches -- Svelte trims a bare space (even `&#32;`) at a block's edge, so the gap after "column 5:" needs the mustache -->
<span
    >{#if position}<span class="theme-problem-position">{tString('settings.theme.status.position', position)}</span
        >{' '}{/if}<Trans key={message.key} params={message.params} snippets={{ code: codeTag }} /></span
>
<!-- eslint-enable svelte/no-useless-mustaches -->

<style>
    .theme-problem-position {
        font-variant-numeric: tabular-nums;
    }

    .theme-code {
        font-family: var(--font-mono);
        overflow-wrap: anywhere;
    }
</style>
