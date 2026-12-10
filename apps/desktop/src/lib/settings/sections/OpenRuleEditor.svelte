<script lang="ts">
    /**
     * The inline editor for one open-with rule, inside `OpenRulesCard.svelte`: an
     * extensions field and an app chooser, with Save and Cancel. It replaces the rule's
     * row while editing, or sits under the list while adding.
     *
     * The field takes `flac, mp3`, `.flac .mp3`, or `*.flac` (`parseExtensionsInput`).
     * The chooser lists the apps that open ALL those extensions, asked again a moment
     * after the typing stops, then "Choose an app…" for any other app. The backend
     * checks every save and says why it refused (`OpenRuleRefusal`); the reason shows
     * under the field, worded by `#lib/open-rules/refusal-message.ts`.
     *
     * Enter in the field saves; Escape cancels without reaching the window, which
     * would otherwise close Settings.
     */
    import { onMount, tick } from 'svelte'
    import TextInput from '#lib/ui/TextInput.svelte'
    import Select from '#lib/ui/Select.svelte'
    import Button from '#lib/ui/Button.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { noticeIfPickerRefused } from '#lib/updates/picker-refused.js'
    import { getAppLogger } from '#lib/logging/logger.js'
    import {
        asOpenRuleRefusal,
        openRulesAppsForExtensions,
        openRulesPickApp,
        openRulesSave,
        type OpenRule,
        type OpenRuleView,
        type RuleApp,
        type OpenRuleAppChoice,
    } from '#lib/tauri-commands/index.js'
    import {
        CHOOSE_RULE_APP_VALUE,
        appForKey,
        extensionsFieldText,
        formatExtensions,
        parseExtensionsInput,
        ruleAppKey,
        ruleAppOptions,
        sameRule,
    } from '#lib/open-rules/rule-editor-model.js'
    import { refusalMessage } from '#lib/open-rules/refusal-message.js'

    interface Props {
        /** The rule being edited, or `null` to add one. */
        index: number | null
        /** That rule as it stands, or `null` when adding. */
        initialRule: OpenRule | null
        /** The list the card shows, so a refusal can name another rule's app. */
        rules: readonly OpenRuleView[]
        /** The save went through: the backend's new list, the rule as saved, and where (`null`: added at the end). */
        onSaved: (result: { rules: OpenRuleView[]; rule: OpenRule; index: number | null }) => void
        onCancel: () => void
    }

    const { index, initialRule, rules, onSaved, onCancel }: Props = $props()

    const log = getAppLogger('settings')

    // The rule this editor opened on, kept as it was: the card's rows are keyed by position, so
    // after a change elsewhere `initialRule` can be a different rule in the same slot.
    // svelte-ignore state_referenced_locally
    const openedOn = initialRule

    /** How long the field rests before the chooser asks which apps open what's typed. */
    const CANDIDATES_DEBOUNCE_MS = 250

    // Unique per editor, so two never share ids (only one is open at a time, but the
    // a11y tests mount several).
    const idBase = `open-rule-editor-${index === null ? 'new' : String(index)}`
    const fieldId = `${idBase}-extensions`
    const hintId = `${idBase}-hint`
    const noteId = `${idBase}-note`

    // The editor starts from the rule it was opened on, then follows the person: a
    // later list change doesn't rewrite what they're typing or picking.
    // svelte-ignore state_referenced_locally
    let extensionsText = $state(initialRule === null ? '' : extensionsFieldText(initialRule.extensions))
    // svelte-ignore state_referenced_locally
    let chosenApp = $state<RuleApp | null>(initialRule?.app ?? null)
    let candidates = $state<OpenRuleAppChoice[]>([])
    let note = $state<string | null>(null)
    /** Whether the note is about the extensions (marks the field invalid) or the app. */
    let noteIsAboutExtensions = $state(false)
    let saving = $state(false)
    let fieldElement = $state<HTMLInputElement | undefined>()

    const extensions = $derived(parseExtensionsInput(extensionsText))
    const extraApps = $derived(chosenApp === null ? [] : [chosenApp])
    const appItems = $derived(
        ruleAppOptions(candidates, extraApps, tString('settings.openRules.editor.chooseApp')),
    )
    const groupLabel = $derived(
        initialRule === null
            ? tString('settings.openRules.editor.newRuleLabel')
            : tString('settings.openRules.editor.editRuleLabel', {
                  extensions: formatExtensions(initialRule.extensions),
              }),
    )

    onMount(() => {
        void tick().then(() => fieldElement?.focus())
    })

    // Only the newest answer lands: typing on while an older query is out would
    // otherwise show the list for what was typed before.
    let latestQuery = 0
    $effect(() => {
        const asked = extensions
        if (asked.length === 0) {
            candidates = []
            return
        }
        const query = ++latestQuery
        const timer = setTimeout(() => {
            openRulesAppsForExtensions(asked).then(
                (next) => {
                    if (query === latestQuery) candidates = next
                },
                (err: unknown) => {
                    log.warn('Listing the apps for {extensions} did not work: {err}', { extensions: asked, err })
                },
            )
        }, CANDIDATES_DEBOUNCE_MS)
        return () => {
            clearTimeout(timer)
        }
    })

    async function pickApp(): Promise<void> {
        let picked: RuleApp | null
        try {
            picked = await openRulesPickApp()
        } catch (err) {
            log.warn('The app picker did not open: {err}', { err })
            return
        }
        // Cancelled (or refused by macOS, which raises the restart toast): the chooser keeps what it had.
        if (picked !== null) chosenApp = picked
        else await noticeIfPickerRefused()
    }

    function handleAppChange(value: string): void {
        if (value === CHOOSE_RULE_APP_VALUE) {
            void pickApp()
            return
        }
        chosenApp = appForKey(value, candidates, extraApps)
        if (!noteIsAboutExtensions) note = null
    }

    /** A note about the extensions is answered by changing them, so it goes with the next keystroke. */
    function handleExtensionsInput(): void {
        if (noteIsAboutExtensions) note = null
    }

    function showNote(message: string, aboutExtensions: boolean): void {
        note = message
        noteIsAboutExtensions = aboutExtensions
    }

    async function save(): Promise<void> {
        if (saving) return
        if (chosenApp === null) {
            showNote(tString('settings.openRules.editor.noApp'), false)
            return
        }
        // A change elsewhere can slide the rule to another slot (the menu emptied a rule above
        // it) or change it (the menu added an extension to it). Save where it sits now, and
        // never over another rule or over what changed: the backend writes by position.
        const target = openedOn === null ? null : rules.findIndex((view) => sameRule(view.rule, openedOn))
        if (target === -1) {
            showNote(tString('settings.openRules.refusal.listChanged'), false)
            return
        }
        const rule: OpenRule = { extensions, app: chosenApp }
        saving = true
        try {
            const next = await openRulesSave(target, rule)
            onSaved({ rules: next, rule, index: target })
        } catch (err) {
            const refusal = asOpenRuleRefusal(err)
            if (refusal === null) {
                log.warn('Saving an open-with rule did not work: {err}', { err })
                showNote(tString('settings.openRules.editor.notSaved'), false)
            } else {
                showNote(refusalMessage(refusal, rules), refusal.kind !== 'indexOutOfRange')
                fieldElement?.focus()
            }
        } finally {
            saving = false
        }
    }

    function handleSubmit(event: SubmitEvent): void {
        event.preventDefault()
        void save()
    }

    function handleKeydown(event: KeyboardEvent): void {
        // An open dropdown takes its own Escape first.
        if (event.key !== 'Escape' || event.defaultPrevented) return
        event.preventDefault()
        event.stopPropagation()
        onCancel()
    }
</script>

<!-- The keydown only catches Escape bubbling up from the field, the dropdown, and the
     buttons, which are the keyboard path themselves. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form class="rule-editor" aria-label={groupLabel} onsubmit={handleSubmit} onkeydown={handleKeydown}>
    <div class="editor-field">
        <label for={fieldId}>{tString('settings.openRules.editor.extensionsLabel')}</label>
        <TextInput
            id={fieldId}
            bind:value={extensionsText}
            bind:inputElement={fieldElement}
            size="compact"
            invalid={note !== null && noteIsAboutExtensions}
            autocomplete="off"
            spellcheck={false}
            oninput={handleExtensionsInput}
            aria-describedby={note !== null && noteIsAboutExtensions ? `${hintId} ${noteId}` : hintId}
        />
        <p class="editor-hint type-hint" id={hintId}>{tString('settings.openRules.editor.extensionsHint')}</p>
    </div>

    <div class="editor-field">
        <span aria-hidden="true">{tString('settings.openRules.editor.appLabel')}</span>
        <Select
            items={appItems}
            value={chosenApp === null ? '' : ruleAppKey(chosenApp)}
            onChange={handleAppChange}
            placeholder={tString('settings.openRules.editor.appPlaceholder')}
            ariaLabel={tString('settings.openRules.editor.appLabel')}
            ariaDescribedBy={note !== null && !noteIsAboutExtensions ? noteId : undefined}
        />
    </div>

    {#if note !== null}
        <p class="editor-note type-hint" id={noteId} role="alert">{note}</p>
    {/if}

    <div class="editor-actions">
        <Button size="mini" variant="secondary" onclick={onCancel}>{tString('settings.openRules.editor.cancel')}</Button>
        <Button size="mini" variant="primary" type="submit" disabled={saving}
            >{tString('settings.openRules.editor.save')}</Button
        >
    </div>
</form>

<style>
    .rule-editor {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
        padding: var(--spacing-sm) 0;
    }

    .editor-field {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xxs);
    }

    .editor-hint,
    .editor-note {
        margin: 0;
    }

    .editor-note {
        color: var(--color-error-text);
    }

    .editor-actions {
        display: flex;
        justify-content: flex-end;
        gap: var(--spacing-sm);
    }
</style>
