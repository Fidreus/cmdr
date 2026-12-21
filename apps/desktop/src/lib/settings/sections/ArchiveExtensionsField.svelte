<script lang="ts">
    /**
     * One Enter row's extension list (Settings › Opening files): a field sized to its text, of
     * alphabetical, `, `-joined extensions, with the row's problem under it. The
     * `SettingRow` around it supplies the label (its `<label for>` names this field by the
     * setting id) and the ↺, which resets the row's stored edits. The three fields share one
     * controller (`archive-extension-fields.svelte.ts`), since a problem can span rows.
     */
    import TextArea from '#lib/ui/TextArea.svelte'
    import { observeResizeDeferred } from '#lib/utils/resize-observer-deferred.js'
    import type { ArchiveFormatKey } from '#lib/file-explorer/pane/opening/archive-extension-lists.js'
    import { ARCHIVE_EXTENSIONS_SETTING_IDS } from '../archive-extensions-sync'
    import { useSettingLock } from '../components/setting-lock.svelte'
    import { problemMessage, type ArchiveExtensionFields } from './archive-extension-fields.svelte'

    interface Props {
        row: ArchiveFormatKey
        fields: ArchiveExtensionFields
    }

    const { row, fields }: Props = $props()

    // A row never changes rows, so its setting is fixed for the field's life.
    // svelte-ignore state_referenced_locally
    const id = ARCHIVE_EXTENSIONS_SETTING_IDS[row]
    const lock = useSettingLock(id)
    const problemId = `${id}-problem`

    const problem = $derived(fields.problem(row))
    const message = $derived(problem === null ? '' : problemMessage(problem))

    let textarea = $state<HTMLTextAreaElement>()

    /** Sizes the field to its text, so "is my extension listed?" takes one glance and never a scroll. */
    function fitToContent(element: HTMLTextAreaElement): void {
        element.style.height = 'auto'
        element.style.height = `${String(element.scrollHeight)}px`
    }

    // Refit whenever the text changes.
    $effect(() => {
        fields.text(row)
        if (textarea) fitToContent(textarea)
    })

    // Refit when the width changes (the Settings window resized), since that rewraps the list. Only on a
    // width change: the refit itself changes the height, which a plain size watch would answer again.
    $effect(() => {
        const element = textarea
        if (!element) return
        let width = element.clientWidth
        return observeResizeDeferred(element, () => {
            if (element.clientWidth === width) return
            width = element.clientWidth
            fitToContent(element)
        })
    })

    function handleInput(event: Event & { currentTarget: EventTarget & HTMLTextAreaElement }): void {
        fields.input(row, event.currentTarget.value)
        fitToContent(event.currentTarget)
    }

    function handleBlur(): void {
        fields.commit(row)
    }
</script>

<div class="archive-extensions-field">
    <TextArea
        {id}
        bind:textareaElement={textarea}
        value={fields.text(row)}
        rows={1}
        resizable={false}
        invalid={problem !== null}
        disabled={lock.locked}
        spellcheck={false}
        autocomplete="off"
        autocapitalize="off"
        aria-describedby={lock.describedBy(problem === null ? undefined : problemId)}
        oninput={handleInput}
        onblur={handleBlur}
    />
    <!-- Always mounted and in the accessibility tree, empty and visually hidden while there's nothing to say:
         an alert inserted with its text, or shown from `display: none`, may go unannounced. -->
    <p class="problem type-caption" class:sr-only={message === ''} id={problemId} role="alert">{message}</p>
</div>

<style>
    .archive-extensions-field {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xxs);
        width: 100%;
    }

    .problem {
        margin: 0;
        color: var(--color-error-text);
    }
</style>
