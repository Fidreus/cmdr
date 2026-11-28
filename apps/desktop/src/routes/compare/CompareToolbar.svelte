<script lang="ts">
    /**
     * The compare window's toolbar: which file is on which side (with its encoding), the previous
     * and next change buttons, and the three view switches.
     *
     * Presentational only: the pane owns the view state and every IPC call, and this reports what
     * the person did through callbacks. The switches are the house `Switch`, the buttons the house
     * `Button` with the live key chip (`keyHint`), which draws nothing while a command has no key.
     */
    import { tString } from '#lib/intl/messages.svelte.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import Button from '#lib/ui/Button.svelte'
    import Switch from '#lib/ui/Switch.svelte'
    import type { CompareFileInfo, CompareView } from '#lib/tauri-commands/index.js'
    import { encodingLabel } from './compare-text'

    /** The three switches; `expandedFolds` is the folds' own business. */
    export type CompareViewOption = 'ignoreWhitespace' | 'ignoreLineEndings' | 'showAll'

    interface Props {
        left: CompareFileInfo
        right: CompareFileInfo
        view: CompareView
        /** Whether there's a change to step to: the two buttons dim without one. */
        hasChanges: boolean
        onToggle: (option: CompareViewOption, on: boolean) => void
        onPrevChange: () => void
        onNextChange: () => void
    }

    const { left, right, view, hasChanges, onToggle, onPrevChange, onNextChange }: Props = $props()
</script>

{#snippet file(side: string, info: CompareFileInfo)}
    <span class="file">
        <span class="sr-only">{side}</span>
        <span class="file-name" use:tooltip={{ text: info.fileName, overflowOnly: true }}>{info.fileName}</span>
        {#if info.encoding !== null}<span class="encoding">{encodingLabel(info.encoding)}</span>{/if}
    </span>
{/snippet}

<div class="compare-toolbar" role="toolbar" data-tauri-drag-region aria-label={tString('compare.text.toolbar.ariaLabel')}>
    <div class="files">
        {@render file(tString('compare.text.side.left'), left)}
        {@render file(tString('compare.text.side.right'), right)}
    </div>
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
        justify-content: space-between;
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

    .files {
        display: flex;
        flex: 1;
        gap: var(--spacing-md);
        min-width: 0;
    }

    .file {
        display: flex;
        flex: 1;
        align-items: baseline;
        gap: var(--spacing-xs);
        min-width: 0;
    }

    .file-name {
        overflow: hidden;
        font-weight: 600;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .encoding {
        flex-shrink: 0;
        color: var(--color-text-secondary);
        font-size: var(--font-size-xs);
    }

    .controls {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-sm);
    }
</style>
