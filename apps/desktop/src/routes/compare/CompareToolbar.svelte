<script lang="ts">
    /**
     * The compare window's toolbar, which is also its title bar: the previous and next change
     * buttons and the three view switches. The filenames head their own columns (`CompareTextPane`).
     *
     * Presentational only: the pane owns the view state and every IPC call, and this reports what
     * the person did through callbacks. The switches are the house `Switch`, the buttons the house
     * `Button` with the live key chip (`keyHint`), which draws nothing while a command has no key.
     */
    import { tString } from '#lib/intl/messages.svelte.js'
    import Button from '#lib/ui/Button.svelte'
    import Switch from '#lib/ui/Switch.svelte'
    import type { CompareView } from '#lib/tauri-commands/index.js'

    /** The three switches; `expandedFolds` is the folds' own business. */
    export type CompareViewOption = 'ignoreWhitespace' | 'ignoreLineEndings' | 'showAll'

    interface Props {
        view: CompareView
        /** Whether there's a change to step to: the two buttons dim without one. */
        hasChanges: boolean
        onToggle: (option: CompareViewOption, on: boolean) => void
        onPrevChange: () => void
        onNextChange: () => void
    }

    const { view, hasChanges, onToggle, onPrevChange, onNextChange }: Props = $props()
</script>

<div class="compare-toolbar" role="toolbar" data-tauri-drag-region aria-label={tString('compare.text.toolbar.ariaLabel')}>
    <div class="controls">
        <Button
            size="mini"
            disabled={!hasChanges}
            keyHint={{ commandId: 'compare.prevChange' }}
            onclick={onPrevChange}>{tString('compare.text.toolbar.prevChange')}</Button
        >
        <Button
            size="mini"
            disabled={!hasChanges}
            keyHint={{ commandId: 'compare.nextChange' }}
            onclick={onNextChange}>{tString('compare.text.toolbar.nextChange')}</Button
        >
        <Switch
            checked={view.ignoreWhitespace}
            onCheckedChange={(on: boolean) => {
                onToggle('ignoreWhitespace', on)
            }}>{tString('compare.text.toolbar.ignoreWhitespace')}</Switch
        >
        <Switch
            checked={view.ignoreLineEndings}
            onCheckedChange={(on: boolean) => {
                onToggle('ignoreLineEndings', on)
            }}>{tString('compare.text.toolbar.ignoreLineEndings')}</Switch
        >
        <Switch
            checked={view.showAll}
            onCheckedChange={(on: boolean) => {
                onToggle('showAll', on)
            }}>{tString('compare.text.toolbar.showAll')}</Switch
        >
    </div>
</div>

<style>
    .compare-toolbar {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        justify-content: flex-end;
        gap: var(--spacing-xs) var(--spacing-md);
        padding: var(--spacing-xs) var(--spacing-sm);
        background: var(--color-bg-secondary);
        border-bottom: 1px solid var(--color-border-strong);
        flex-shrink: 0;
        /* The window's title bar: `+layout.svelte` sets the height under an overlay title bar. */
        min-height: var(--titlebar-height);
    }

    /* The window buttons sit on this bar under an overlay title bar (`open-compare.ts` places them like the
       viewer's), so a 72 px gutter keeps them clear. A pseudo-element, since stylelint forbids raw px in
       `padding`. Elsewhere the OS draws them outside the webview (`app.css` § Window chrome). */
    :global(:root[data-overlay-title-bar]) .compare-toolbar::before {
        content: '';
        display: block;
        width: 72px;
        flex-shrink: 0;
    }





    .controls {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-sm);
    }
</style>
