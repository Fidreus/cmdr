<script lang="ts">
    /**
     * The compare window's toolbar, which is also its title bar: the previous and next change
     * buttons, how many differences there are (and which one a jump landed on), and at the right
     * the four view options as toggle chips, each with its key printed on it. Where the window is
     * too narrow for the chips, they fold into a gear opening the same four as a house `Menu`.
     *
     * Presentational only: the pane owns the options and every IPC call, and this reports what the
     * person did through `onToggle`. The change buttons' tooltips name their live keys.
     */
    import { onDestroy } from 'svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { MessageKey } from '#lib/intl/keys.gen.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { shortcutAsText } from '#lib/shortcuts/reactive-shortcuts.svelte.js'
    import Chip from '#lib/ui/Chip.svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import Menu from '#lib/ui/Menu.svelte'
    import { createMenu } from '#lib/ui/menu-controller.svelte.js'
    import type { MenuSection } from '#lib/ui/menu-types'
    import { COMPARE_OPTION_COMMANDS, type CompareOption } from './compare-keyboard'
    import type { CompareOptions } from './compare-prefs'
    import { chipsFit } from './compare-toolbar-fit'

    interface Props {
        /** The four toggles' states. */
        options: CompareOptions
        /** Change blocks in the layout on screen. */
        changes: number
        /** The 1-based change the last jump landed on, while the person hasn't scrolled away from it. */
        currentChange: number | null
        onToggle: (option: CompareOption, on: boolean) => void
        onPrevChange: () => void
        onNextChange: () => void
    }

    const { options, changes, currentChange, onToggle, onPrevChange, onNextChange }: Props = $props()

    const LABELS: Record<CompareOption, MessageKey> = {
        ignoreWhitespace: 'compare.text.toolbar.ignoreWhitespace',
        ignoreLineEndings: 'compare.text.toolbar.ignoreLineEndings',
        showAll: 'compare.text.toolbar.showAll',
        alignChanges: 'compare.text.toolbar.alignChanges',
    }
    const ORDER = Object.keys(COMPARE_OPTION_COMMANDS) as CompareOption[]

    let gearButton = $state<HTMLButtonElement>()
    /** The chip row's natural width (measured even while folded), and the room it has where it sits. */
    let chipsWidth = $state(0)
    let spacerWidth = $state(0)
    let rightWidth = $state(0)
    const folded = $derived(!chipsFit({ free: spacerWidth + rightWidth, chips: chipsWidth }))

    const prevShortcut = $derived(shortcutAsText('compare.prevChange', 'tooltip'))
    const nextShortcut = $derived(shortcutAsText('compare.nextChange', 'tooltip'))

    const sections = $derived<MenuSection<CompareOption>[]>([
        {
            id: 'options',
            items: ORDER.map((option) => ({
                value: option,
                label: tString(LABELS[option]),
                check: { kind: 'toggle' as const, checked: options[option] },
                data: option,
            })),
        },
    ])

    const menu = createMenu<CompareOption>({
        getSections: () => sections,
        onSelect: (item) => {
            const option = item.data
            if (option !== undefined) onToggle(option, !options[option])
        },
        restoreFocus: () => {
            gearButton?.focus()
        },
    })

    // A widened window drops the gear while its menu is open: close the menu with it.
    $effect(() => {
        if (!folded && menu.isOpen) menu.close()
    })

    onDestroy(() => {
        menu.destroy()
    })
</script>

<div class="compare-toolbar" role="toolbar" data-tauri-drag-region aria-label={tString('compare.text.toolbar.ariaLabel')}>
    <button
        type="button"
        class="icon-button"
        disabled={changes === 0}
        aria-label={tString('compare.text.toolbar.prevChange')}
        use:tooltip={{ text: tString('compare.text.toolbar.prevChange'), shortcut: prevShortcut }}
        onclick={onPrevChange}
    >
        <Icon name="arrow-up" size={15} aria-hidden="true" />
    </button>
    <button
        type="button"
        class="icon-button"
        disabled={changes === 0}
        aria-label={tString('compare.text.toolbar.nextChange')}
        use:tooltip={{ text: tString('compare.text.toolbar.nextChange'), shortcut: nextShortcut }}
        onclick={onNextChange}
    >
        <Icon name="arrow-down" size={15} aria-hidden="true" />
    </button>
    <span class="count" data-compare-count>{tString('compare.text.toolbar.differences', { count: changes })}</span>
    {#if currentChange !== null && changes > 0}
        <span class="position" data-compare-position
            >{tString('compare.text.toolbar.position', { index: currentChange, total: changes })}</span
        >
    {/if}
    <span class="spacer" data-tauri-drag-region bind:offsetWidth={spacerWidth}></span>
    <div class="right" bind:offsetWidth={rightWidth}>
        <!-- Always laid out, so its width is known while folded; folded, it's invisible and out of the tab order. -->
        <div class="chips" class:folded data-compare-chips bind:offsetWidth={chipsWidth} inert={folded}>
            {#each ORDER as option (option)}
                <Chip
                    variant="toggle"
                    label={tString(LABELS[option])}
                    pressed={options[option]}
                    keyHint={{ commandId: COMPARE_OPTION_COMMANDS[option] }}
                    onActivate={() => {
                        onToggle(option, !options[option])
                    }}
                />
            {/each}
        </div>
        {#if folded}
            <button
                type="button"
                class="icon-button"
                bind:this={gearButton}
                aria-label={tString('compare.text.toolbar.viewOptions')}
                aria-haspopup="menu"
                aria-expanded={menu.isOpen}
                use:tooltip={menu.isOpen ? '' : tString('compare.text.toolbar.viewOptions')}
                onclick={() => {
                    if (gearButton) menu.toggleUnder(gearButton)
                }}
            >
                <Icon name="settings" size={15} aria-hidden="true" />
            </button>
        {/if}
    </div>
</div>

<Menu {menu} ariaLabel={tString('compare.text.toolbar.viewOptions')} />

<style>
    .compare-toolbar {
        display: flex;
        flex-shrink: 0;
        align-items: center;
        gap: var(--spacing-xs);
        padding: 0 var(--spacing-sm);
        background: var(--color-bg-secondary);
        border-bottom: 1px solid var(--color-border);
        color: var(--color-text-secondary);
        font-size: var(--font-size-sm);
        /* The window's title bar: `+layout.svelte` sets the height under an overlay title bar. */
        min-height: var(--titlebar-height);
        overflow: clip;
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

    .icon-button {
        display: flex;
        flex-shrink: 0;
        align-items: center;
        justify-content: center;
        width: calc(24px * var(--font-scale));
        height: calc(24px * var(--font-scale));
        padding: 0;
        border: none;
        border-radius: var(--radius-sm);
        background: none;
        color: var(--color-text-secondary);
        cursor: default;
    }

    .icon-button:hover:not(:disabled) {
        background: var(--color-tint-hover);
        color: var(--color-text-primary);
    }

    .icon-button[aria-expanded='true'] {
        background: var(--color-tint-hover);
        color: var(--color-text-primary);
    }

    .icon-button:disabled {
        opacity: 0.4;
    }

    .count {
        flex-shrink: 0;
        margin-left: var(--spacing-xs);
        color: var(--color-text-secondary);
        font-variant-numeric: tabular-nums;
        white-space: nowrap;
    }

    .position {
        flex-shrink: 0;
        padding-left: var(--spacing-sm);
        border-left: 1px solid var(--color-border);
        color: var(--color-text-secondary);
        font-variant-numeric: tabular-nums;
        white-space: nowrap;
    }

    .spacer {
        flex: 1;
        align-self: stretch;
    }

    .right {
        position: relative;
        display: flex;
        flex-shrink: 0;
        align-items: center;
    }

    .chips {
        display: flex;
        flex-shrink: 0;
        gap: var(--spacing-xs);
    }

    /* Folded: still laid out at its natural width (that's what says when it fits again), but takes no room. */
    .chips.folded {
        position: absolute;
        right: 0;
        visibility: hidden;
        pointer-events: none;
    }
</style>
