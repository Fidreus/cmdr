<script lang="ts">
    /**
     * A toast's action row: every button a toast offers sits in one of these, string toasts'
     * "Send error report…" and component bodies alike (`toast-body-layout.test.ts` holds bodies
     * to it). One row, so a long locale can't break a label in one toast and not another.
     *
     * The row asks for its natural one-line width, and `ToastItem` grows past its default width
     * to give it that (`ui/DETAILS.md` § Toast system). Only a row wider than the window allows
     * wraps, and then whole buttons move to the next line, never part of a label.
     *
     * In a once-ever toast, the row draws "You'll only see this once." above itself, so it's
     * read before a button is (`toast-once-note.svelte.ts`).
     *
     * Write the buttons in macOS order (dismissive first, primary last), each its own child of
     * the row. Where the platform puts the affirmative button first (Windows, KDE), the row shows
     * them reversed and the keyboard walk follows: the rule a dialog footer obeys
     * (`dialog-keys.ts::affirmativeButtonFirst`).
     */
    import type { Snippet } from 'svelte'
    import ToastOnceNote from './ToastOnceNote.svelte'
    import { registerActionRow } from './toast-once-note.svelte'
    import { affirmativeButtonFirst } from '../dialog-keys'

    interface Props {
        children: Snippet
    }

    const { children }: Props = $props()
    const onceNote = registerActionRow()
    const affirmativeFirst = affirmativeButtonFirst()
</script>

<!-- `{/if}` and the row touch: a line break between them is a text node every toast's body would gain. -->
{#if onceNote?.once}<ToastOnceNote />{/if}<div
    class="toast-actions"
    class:after-once-note={onceNote?.once}
    class:affirmative-first={affirmativeFirst}
    data-focus-order={affirmativeFirst ? 'reverse' : undefined}
>
    {@render children()}
</div>

<style>
    /* `width: max-content` makes the row's one-line width its MINIMUM width too, which is what
       lets the toast's `min-width: min-content` grow to it. `--spacing-toast-actions-max` (`app.css`) caps that at what the window allows; past it, `flex-wrap` moves whole buttons
       down. `margin-left: auto` keeps the row right-aligned when the toast is wider anyway. */
    .toast-actions {
        display: flex;
        flex-wrap: wrap;
        justify-content: flex-end;
        align-items: center;
        gap: var(--spacing-sm);
        width: max-content;
        max-width: var(--spacing-toast-actions-max);
        margin-top: var(--spacing-md);
        margin-left: auto;
        /* The frame's `overflow-wrap: anywhere` (for long paths in the text) would otherwise
           let a label break mid-word; `Button` resets it too, this covers link-shaped actions. */
        overflow-wrap: normal;
        white-space: nowrap;
    }

    /* `dialogButtonOrder: affirmativeFirst` (Windows, KDE): the same buttons, primary first.
       In `row-reverse` the main start is the right edge, so `flex-start` keeps a wrapped
       line right-aligned. */
    .toast-actions.affirmative-first {
        flex-direction: row-reverse;
        justify-content: flex-start;
    }

    /* The note sits a body-to-row gap below the text, so the row hugs the note it belongs to. */
    .toast-actions.after-once-note {
        margin-top: var(--spacing-xs);
    }
</style>
