<script lang="ts">
    /**
     * The inline editor for one open-with rule, inside `OpenRulesCard.svelte`: an
     * extensions field and one app chooser each for Open, View, and Edit, with Save and
     * Cancel. It replaces the rule's row while editing, or sits under the list while adding.
     *
     * The field takes `flac, mp3`, `.flac .mp3`, or `*.flac` (`parseExtensionsInput`).
     * Each chooser starts with the row that names no app for that role, saying where the
     * files go then. Under it come the apps that open ALL those extensions, asked again a
     * moment after the typing stops, and "Choose an app…" for any other app. The label
     * above it shows the role's key.
     *
     * The backend checks every save and says why it refused (`OpenRuleRefusal`); the
     * reason shows above the buttons, worded by `#lib/open-rules/refusal-message.ts`.
     *
     * Enter in the field saves; Escape cancels without reaching the window, which
     * would otherwise close Settings.
     */
    import { onMount, tick } from 'svelte'
    import TextInput from '#lib/ui/TextInput.svelte'
    import Select from '#lib/ui/Select.svelte'
    import Button from '#lib/ui/Button.svelte'
    import ShortcutChip from '#lib/ui/ShortcutChip.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { MessageKey } from '#lib/intl/keys.gen.js'
    import type { CommandId } from '#lib/commands/index.js'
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
        type RuleRole,
        type OpenRuleAppChoice,
    } from '#lib/tauri-commands/index.js'
    import {
        CHOOSE_RULE_APP_VALUE,
        NO_RULE_APP_VALUE,
        RULE_ROLES,
        appForKey,
        extensionsFieldText,
        formatExtensions,
        parseExtensionsInput,
        ruleAppKey,
        ruleAppOptions,
        ruleApps,
        sameRule,
        type ExtraRuleApp,
    } from '#lib/open-rules/rule-editor-model.js'
    import { refusalIsAboutExtensions, refusalMessage } from '#lib/open-rules/refusal-message.js'

    interface Props {
        /** The rule being edited, or `null` to add one. */
        index: number | null
        /** That rule as the card shows it, or `null` when adding. */
        initialView: OpenRuleView | null
        /** The list the card shows, where a save finds the rule's current slot. */
        rules: readonly OpenRuleView[]
        /** The save went through: the backend's new list, the rule as saved, and where (`null`: added at the end). */
        onSaved: (result: { rules: OpenRuleView[]; rule: OpenRule; index: number | null }) => void
        onCancel: () => void
    }

    const { index, initialView, rules, onSaved, onCancel }: Props = $props()

    const log = getAppLogger('settings')

    /** Per role: the label, the command whose key it shows, and the row that names no app. */
    const CHOOSERS: Record<RuleRole, { labelKey: MessageKey; commandId: CommandId; noAppKey: MessageKey }> = {
        open: {
            labelKey: 'settings.openRules.role.open',
            commandId: 'nav.open',
            noAppKey: 'settings.openRules.editor.noRule.open',
        },
        view: {
            labelKey: 'settings.openRules.role.view',
            commandId: 'file.viewInApp',
            noAppKey: 'settings.openRules.editor.noRule.view',
        },
        edit: {
            labelKey: 'settings.openRules.role.edit',
            commandId: 'file.edit',
            noAppKey: 'settings.openRules.editor.noRule.edit',
        },
    }

    // The rule this editor opened on, kept as it was: the card's rows are keyed by position, so
    // after a change elsewhere `initialView` can be a different rule in the same slot.
    // svelte-ignore state_referenced_locally
    const openedOn = initialView

    /** How long the field rests before the choosers ask which apps open what's typed. */
    const CANDIDATES_DEBOUNCE_MS = 250

    // Unique per editor, so two never share ids (only one is open at a time, but the
    // a11y tests mount several).
    const idBase = `open-rule-editor-${index === null ? 'new' : String(index)}`
    const fieldId = `${idBase}-extensions`
    const hintId = `${idBase}-hint`
    const noteId = `${idBase}-note`

    function appsByRole(view: OpenRuleView | null): Record<RuleRole, ExtraRuleApp | null> {
        const apps: Record<RuleRole, ExtraRuleApp | null> = { open: null, view: null, edit: null }
        if (view !== null) for (const { role, app, icon } of ruleApps(view)) apps[role] = { app, icon }
        return apps
    }

    // The editor starts from the rule it was opened on, then follows the person: a
    // later list change doesn't rewrite what they're typing or picking.
    let extensionsText = $state(openedOn === null ? '' : extensionsFieldText(openedOn.rule.extensions))
    const chosen = $state(appsByRole(openedOn))
    let candidates = $state<OpenRuleAppChoice[]>([])
    let note = $state<string | null>(null)
    /** Whether the note is about the extensions (marks the field invalid) or the apps. */
    let noteIsAboutExtensions = $state(false)
    let saving = $state(false)
    let formElement = $state<HTMLFormElement | undefined>()
    let fieldElement = $state<HTMLInputElement | undefined>()
    let choosersElement = $state<HTMLElement | undefined>()

    const extensions = $derived(parseExtensionsInput(extensionsText))
    const groupLabel = $derived(
        openedOn === null
            ? tString('settings.openRules.editor.newRuleLabel')
            : tString('settings.openRules.editor.editRuleLabel', {
                  extensions: formatExtensions(openedOn.rule.extensions),
              }),
    )

    onMount(() => {
        void tick().then(() => {
            fieldElement?.focus()
            showWholeForm()
        })
    })

    /** Under a few rules the form's end is below the window, and a refused Save would explain itself unseen. */
    function showWholeForm(): void {
        formElement?.scrollIntoView({ block: 'nearest' })
    }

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

    async function pickApp(role: RuleRole): Promise<void> {
        let picked: RuleApp | null
        try {
            picked = await openRulesPickApp()
        } catch (err) {
            log.warn('The app picker did not open: {err}', { err })
            return
        }
        // Cancelled (or refused by macOS, which raises the restart toast): the chooser keeps what it had.
        if (picked !== null) choose(role, { app: picked, icon: null })
        else await noticeIfPickerRefused()
    }

    /** A note about the apps is answered by picking one, so it goes with the pick. */
    function choose(role: RuleRole, app: ExtraRuleApp | null): void {
        chosen[role] = app
        if (!noteIsAboutExtensions) note = null
    }

    function handleAppChange(role: RuleRole, value: string): void {
        if (value === CHOOSE_RULE_APP_VALUE) void pickApp(role)
        else if (value === NO_RULE_APP_VALUE) choose(role, null)
        else choose(role, appForKey(value, candidates, chosen[role]))
    }

    /** A note about the extensions is answered by changing them, so it goes with the next keystroke. */
    function handleExtensionsInput(): void {
        if (noteIsAboutExtensions) note = null
    }

    function showNote(message: string, aboutExtensions: boolean): void {
        note = message
        noteIsAboutExtensions = aboutExtensions
        // Once the note has its line, and after the focus move.
        void tick().then(showWholeForm)
    }

    function editedRule(): OpenRule {
        return {
            extensions,
            open: chosen.open?.app ?? null,
            view: chosen.view?.app ?? null,
            edit: chosen.edit?.app ?? null,
        }
    }

    function explainNotSaved(err: unknown): void {
        const refusal = asOpenRuleRefusal(err)
        if (refusal === null) {
            log.warn('Saving an open-with rule did not work: {err}', { err })
            showNote(tString('settings.openRules.editor.notSaved'), false)
            return
        }
        showNote(refusalMessage(refusal), refusalIsAboutExtensions(refusal))
        // To the first control that answers it.
        if (refusal.kind === 'noApp') choosersElement?.querySelector<HTMLElement>('.select-trigger')?.focus()
        else fieldElement?.focus()
    }

    async function save(): Promise<void> {
        if (saving) return
        // A change elsewhere can slide the rule to another slot (the menu emptied a rule above
        // it) or change it (the menu added an extension to it). Save where it sits now, and
        // never over another rule or over what changed: the backend writes by position.
        const target = openedOn === null ? null : rules.findIndex((view) => sameRule(view.rule, openedOn.rule))
        if (target === -1) {
            showNote(tString('settings.openRules.refusal.listChanged'), false)
            return
        }
        const rule = editedRule()
        saving = true
        try {
            const next = await openRulesSave(target, rule)
            onSaved({ rules: next, rule, index: target })
        } catch (err) {
            explainNotSaved(err)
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
<form
    class="rule-editor"
    aria-label={groupLabel}
    bind:this={formElement}
    onsubmit={handleSubmit}
    onkeydown={handleKeydown}
>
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

    <div class="editor-choosers" bind:this={choosersElement}>
        {#each RULE_ROLES as role (role)}
            {@const { labelKey, commandId, noAppKey } = CHOOSERS[role]}
            {@const app = chosen[role]}
            <div class="editor-field">
                <span class="chooser-label">
                    <span aria-hidden="true">{tString(labelKey)}</span>
                    <!-- Not clickable: a click opens the shortcut settings and takes this half-filled form away. -->
                    <ShortcutChip {commandId} size="sm" clickable={false} />
                </span>
                <Select
                    items={ruleAppOptions(candidates, app, {
                        noApp: tString(noAppKey),
                        chooseApp: tString('settings.openRules.editor.chooseApp'),
                    })}
                    value={app === null ? NO_RULE_APP_VALUE : ruleAppKey(app.app)}
                    onChange={(value: string) => {
                        handleAppChange(role, value)
                    }}
                    ariaLabel={tString(labelKey)}
                    ariaDescribedBy={note !== null && !noteIsAboutExtensions ? noteId : undefined}
                />
            </div>
        {/each}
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
        /* Room below the buttons, and above the field under the page's fading top edge. */
        scroll-margin-block: var(--spacing-2xl) var(--spacing-lg);
    }

    .editor-choosers {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
    }

    .editor-field {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xxs);
    }

    .chooser-label {
        display: flex;
        align-items: center;
        gap: calc(var(--spacing-xs) + var(--spacing-xxs));
    }

    /* The dropdown's text starts where its label does; the pill shows only on hover. */
    .editor-choosers :global(.select-trigger) {
        margin-left: calc(-1 * var(--spacing-sm));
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
