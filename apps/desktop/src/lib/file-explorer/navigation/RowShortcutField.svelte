<script lang="ts">
    /**
     * A picker row's "Set shortcut key" capture, at the right of the row, wherever the row is
     * shown (the ⌃D menu, the switcher's favorites and volume rows). Renders nothing unless this
     * row's letter is being set. The keys are `row-letters.svelte.ts`'s.
     */
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { RowLetters } from './row-letters.svelte'

    interface Props {
        letters: RowLetters
        /** The row's picker id: `fav-<id>` for a favorite, the volume id otherwise. */
        rowId: string
        /** What the row is called, for the screen reader's label. */
        name: string
        /** The capture `<input>`, which the controller focuses when the edit starts. */
        shortcutInput?: HTMLInputElement
    }

    /* eslint-disable prefer-const -- $bindable() requires `let` destructuring */
    let { letters, rowId, name, shortcutInput = $bindable() }: Props = $props()
    /* eslint-enable prefer-const */
</script>

{#if letters.editingRowId === rowId}
    <!-- eslint-disable-next-line cmdr/prefer-ui-primitive -- This read-only, one-key capture sits inside a menu row, not a framed text field. -->
    <input
        class="row-shortcut-input"
        bind:this={shortcutInput}
        readonly
        value={letters.letterOf(rowId) ?? ''}
        placeholder={tString('fileExplorer.navigation.favoriteShortcutPrompt')}
        aria-label={tString('fileExplorer.navigation.favoriteShortcutAriaLabel', { name })}
        onkeydown={(event: KeyboardEvent) => { letters.handleKeyDown(event, rowId) }}
        onblur={letters.cancelEdit}
    />
{/if}

<style>
    .row-shortcut-input {
        width: 112px;
        margin-left: auto;
        font: inherit;
        text-align: right;
        color: var(--color-text-primary);
        background-color: var(--color-bg-primary);
        border: 1px solid var(--color-accent);
        border-radius: var(--radius-sm);
        padding: 0 var(--spacing-xxs);
    }

    .row-shortcut-input:focus {
        outline: none; /* allowed-focus-ring: the accent border is the focus indicator */
    }
</style>
