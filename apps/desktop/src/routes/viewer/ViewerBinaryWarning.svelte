<!--
    Banner explaining that the file viewer shows raw bytes; the user
    probably wanted Quick Look or "Open in associated app" (each by its
    live key, dropped from the sentence once unbound, or double-click).
    Presentational: the page decides when it shows. "Close" dismisses this
    instance; "Never show this warning again" flips a persisted setting.
-->
<script lang="ts">
    import type { Snippet } from 'svelte'
    import ShortcutChip from '#lib/ui/ShortcutChip.svelte'
    import { commandHasShortcut } from '#lib/shortcuts/reactive-shortcuts.svelte.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import Trans from '#lib/intl/Trans.svelte'
    import { binaryWarningKey } from './binary-warning'

    interface Props {
        /** What the file is, as the sentence picks its words by. */
        category: string
        ext: string
        onDismiss: () => void
        onSuppress: () => void
    }

    const { category, ext, onDismiss, onSuppress }: Props = $props()

    const quickLookBound = $derived(commandHasShortcut('file.quickLook'))
    const openBound = $derived(commandHasShortcut('nav.open'))
</script>

<aside class="binary-warning" role="note">
    <p class="binary-warning-text">
        {#snippet kindSnippet(children: Snippet)}<strong>{@render children()}</strong>{/snippet}
        <!-- Non-clickable: a chip's deep link opens Settings, which this restricted window can't create. -->
        {#snippet quickLookKey(children: Snippet)}<ShortcutChip
                commandId="file.quickLook"
                clickable={false}
            />{@render children()}{/snippet}
        {#snippet openKey(children: Snippet)}<ShortcutChip
                commandId="nav.open"
                clickable={false}
            />{@render children()}{/snippet}
        <Trans
            key={binaryWarningKey({ quickLookBound, openBound })}
            params={{ category, ext }}
            snippets={{ kindName: kindSnippet, quickLookKey, openKey }}
        />
    </p>
    <div class="binary-warning-actions">
        <button type="button" class="binary-warning-action" onclick={onDismiss}
            >{tString('viewer.binaryWarning.dismiss')}</button
        >
        <button type="button" class="binary-warning-action" onclick={onSuppress}
            >{tString('viewer.binaryWarning.suppressForever')}</button
        >
    </div>
</aside>

<style>
    /* Binary-file warning banner. Reuses the existing error palette
       (`--color-error-bg/text/border`) and the shared `ShortcutChip` for the
       key hints so it reads as part of Cmdr's visual language, not a one-off.
       Bottom border mirrors the search bar's (`ViewerSearchBar.svelte`). */
    .binary-warning {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
        padding: var(--spacing-sm) var(--spacing-md);
        background: var(--color-error-bg);
        color: var(--color-error-text);
        border-bottom: 1px solid var(--color-error-border);
        flex-shrink: 0;
        font-size: var(--font-size-sm); /* allowed-typography: banner text, small text in the error colour has no named text style */
        line-height: var(--font-line-height-normal);
    }

    .binary-warning-text {
        margin: 0;
    }

    .binary-warning-actions {
        display: flex;
        justify-content: flex-end;
        gap: var(--spacing-md);
    }

    /* Same shape as `LinkButton.svelte` — error-tinted to fit the banner
       (the global accent would clash with the red bg), but the rest is
       identical: underline always, no per-state recolor, same focus ring
       conventions. Both action buttons share this class; we don't fork
       "Close" vs "Never show again" visually. */
    .binary-warning-action {
        font: inherit;
        background: none;
        border: none;
        padding: 0;
        color: var(--color-error-text);
        text-decoration: underline;
        /* stylelint-disable-next-line declaration-property-value-disallowed-list -- matches LinkButton convention for click affordance */
        cursor: pointer;
    }

    .binary-warning-action:hover {
        text-decoration: underline;
    }
</style>
