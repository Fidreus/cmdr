<script lang="ts">
    // The status corner's word on files being edited in other apps: the most urgent state of any of
    // them, and the way into the list. Nothing while no file is listed. A plain inline box: the
    // corner owns placement (`status-corner/CLAUDE.md`). What it says: `edit-words.ts::editChip`.
    import { tick } from 'svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import Popover from '#lib/ui/Popover.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatKeyCombo } from '#lib/shortcuts/key-capture.js'
    import { afterList } from './edit-focus'
    import { chipSpeaksOf, chipWords, editChip } from './edit-words'
    import RemoteEditList from './RemoteEditList.svelte'
    import { closeRemoteEditList, listedEdits, openRemoteEditList, remoteEditState } from './remote-edit-state.svelte'

    /** A small file is up before “Uploading…” could be read, so it only shows once an upload lasts. */
    const UPLOADING_AFTER_MS = 700

    const listed = $derived(listedEdits())
    const chip = $derived(editChip(listed))
    const isUploading = $derived(chip?.kind === 'uploading')
    let uploadLasts = $state(false)

    $effect(() => {
        if (!isUploading) return
        const timer = setTimeout(() => {
            uploadLasts = true
        }, UPLOADING_AFTER_MS)
        return () => {
            clearTimeout(timer)
            uploadLasts = false
        }
    })

    const label = $derived(
        chip === null
            ? ''
            : chipWords(chip.kind === 'uploading' && !uploadLasts ? 'editing' : chip.kind, listed.length),
    )

    let button = $state<HTMLButtonElement>()

    function toggle(): void {
        if (remoteEditState.listOpen) closeRemoteEditList()
        else openRemoteEditList(chipSpeaksOf(listed))
    }

    $effect(() => {
        if (!remoteEditState.listOpen) return
        return () => {
            void tick().then(() => {
                afterList(button)
            })
        }
    })

    /** The keys a focused control here answers itself, which must not reach the panes behind. */
    const OWN_KEYS = new Set(['Enter', 'Space', 'Tab', '⇧Tab', '↑', '↓', '←', '→', 'Home', 'End', 'Escape'])

    function keepOwnKeys(event: KeyboardEvent): void {
        const combo = formatKeyCombo(event)
        // The button alone leaves the panes their arrows, Tab, and Escape.
        const own = remoteEditState.listOpen ? OWN_KEYS.has(combo) : combo === 'Enter' || combo === 'Space'
        if (own) event.stopPropagation()
    }
</script>

{#if chip !== null}
    <!-- `presentation`: it draws nothing and holds no role; the keys belong to the controls inside. -->
    <div class="wrap" role="presentation" onkeydown={keepOwnKeys}>
        <button
            bind:this={button}
            class="chip type-fine-print"
            class:attention={chip.attention}
            type="button"
            aria-label={tString('remoteEdit.chip.aria', { label })}
            aria-haspopup="dialog"
            aria-expanded={remoteEditState.listOpen}
            data-test="remote-edit-chip"
            onclick={toggle}
        >
            <Icon name="pencil" size={13} />
            <span class="chip-label">{label}</span>
        </button>
        {#if button !== undefined && remoteEditState.listOpen}
            <Popover
                anchor={button}
                open
                onClose={closeRemoteEditList}
                ariaLabel={tString('remoteEdit.list.aria')}
                surface="solid"
                align="end"
            >
                <RemoteEditList edits={listed} focus={remoteEditState.listFocus} />
            </Popover>
        {/if}
    </div>
{/if}

<style>
    /* No box of its own, so the popover (fixed) leaves the row one member wide. */
    .wrap {
        display: contents;
    }

    /* `OperationChip`'s look, beside which it sits. */
    .chip {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        padding: var(--spacing-xxs) var(--spacing-xs);
        border: none;
        border-radius: var(--radius-sm);
        background: transparent;
        pointer-events: auto;
        transition: background var(--transition-base), color var(--transition-base);
    }

    .chip:hover,
    .chip[aria-expanded='true'] {
        background: var(--color-tint-hover);
        color: var(--color-text-secondary);
    }

    .chip.attention,
    .chip.attention:hover {
        color: var(--color-warning-text);
    }

    .chip-label {
        max-width: 16em;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
</style>
