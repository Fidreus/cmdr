<script lang="ts">
    /**
     * The "Opening files" card in `Behavior > Navigation & file ops`: Cmdr's own
     * open-with rules. Each rule says "these extensions open with this app", and Enter,
     * double-click, Open, and Open in app follow it whatever the OS would pick. Where Enter
     * browses inside a rule's type instead, the row says so and names Open in app's key
     * (`OpenRuleEnterNote.svelte`).
     *
     * ❗ **Not a registry setting.** The rules live in the backend's own file
     * (`open-with-rules.json`), which the context menu's "Cmdr rule for .flac files" also
     * writes. So the card reads the list on mount, renders whatever each write returns,
     * and follows `open-rules-changed` for writes from anywhere else. It owns its card
     * frame and gates itself on search (`OpenRulesCard.rows.ts`), like
     * `RevealHandlerCard`, and renders nothing where the OS has no rules
     * (`openWithRules`).
     *
     * One editor at a time (`OpenRuleEditor.svelte`), inline: it replaces the row being
     * edited, or opens under the list for "Add a rule…". Rows are keyed by position, so
     * a live change keeps an open editor and what's typed in it; the save then writes
     * wherever the rule it opened on sits now, and refuses (`listChanged`) when that rule
     * changed or went meanwhile, so it never lands on another rule's slot. Closing it puts focus back on
     * the button that opened it; a removal moves focus to the next row's Edit, or to
     * "Add a rule…". Saves and removals are spoken through a live region, since the row
     * that said what changed is gone or rewritten.
     *
     * Rationale: `sections/DETAILS.md` § "Open-with rules".
     */
    import { onMount, tick } from 'svelte'
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import Button from '#lib/ui/Button.svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import LiveAnnouncer from '#lib/ui/LiveAnnouncer.svelte'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { getAppLogger } from '#lib/logging/logger.js'
    import { createShouldShow } from '#lib/settings/settings-search.js'
    import { hasCapability } from '#lib/platform/index.js'
    import {
        onOpenRulesChanged,
        openRulesList,
        openRulesRemove,
        type OpenRule,
        type OpenRuleView,
    } from '#lib/tauri-commands/index.js'
    import { formatExtensions } from '#lib/open-rules/rule-editor-model.js'
    import { OPEN_RULES_ANCHOR_ID } from '#lib/open-rules/open-rules-settings-link.js'
    import OpenRuleEditor from './OpenRuleEditor.svelte'
    import OpenRuleEnterNote from './OpenRuleEnterNote.svelte'

    interface Props {
        searchQuery: string
    }

    const { searchQuery }: Props = $props()

    const log = getAppLogger('settings')
    const offered = hasCapability('openWithRules')
    const shouldShow = $derived(createShouldShow(searchQuery))

    /** `null` until the first answer lands, so the empty state never flashes before a real list. */
    let rules = $state<OpenRuleView[] | null>(null)
    /** The open editor: `index: null` adds a rule. `null` when none is open. */
    let editing = $state<{ index: number | null } | null>(null)
    let announcer: { announce: (message: string) => void } | undefined = $state()
    let addButtonHost = $state<HTMLElement | undefined>()
    let listElement = $state<HTMLElement | undefined>()

    onMount(() => {
        if (!offered) return
        let unlisten: (() => void) | null = null
        let disposed = false
        void openRulesList().then(
            (list) => {
                // An event that landed first is newer than this answer.
                if (rules === null) rules = list
            },
            (err: unknown) => {
                log.warn('Listing the open-with rules did not work: {err}', { err })
            },
        )
        void onOpenRulesChanged((next) => {
            rules = next
        }).then((stop) => {
            if (disposed) stop()
            else unlisten = stop
        })
        return () => {
            disposed = true
            unlisten?.()
        }
    })

    // A change from elsewhere can take away the rule being edited; close its editor
    // rather than leave every button disabled behind a form that's gone.
    $effect(() => {
        if (editing?.index != null && rules !== null && editing.index >= rules.length) editing = null
    })

    function rowTextId(index: number): string {
        return `open-rule-${String(index)}`
    }

    /** Focuses the first element matching `selector` once the DOM settles, else "Add a rule…". */
    async function focusAfterRender(selector: string | null): Promise<void> {
        await tick()
        const target = selector === null ? null : listElement?.querySelector<HTMLElement>(selector)
        ;(target ?? addButtonHost?.querySelector<HTMLElement>('button'))?.focus()
    }

    function startAdding(): void {
        editing = { index: null }
    }

    function startEditing(index: number): void {
        editing = { index }
    }

    function closeEditor(): void {
        const closed = editing
        editing = null
        void focusAfterRender(closed?.index == null ? null : `[data-edit-index="${String(closed.index)}"] button`)
    }

    function handleSaved(result: { rules: OpenRuleView[]; rule: OpenRule; index: number | null }): void {
        rules = result.rules
        announcer?.announce(
            tString('settings.openRules.announce.saved', {
                extensions: formatExtensions(result.rule.extensions),
                appName: result.rule.app.displayName,
            }),
        )
        // The save lands where the rule sits now, which a change elsewhere may have moved.
        editing = null
        void focusAfterRender(result.index === null ? null : `[data-edit-index="${String(result.index)}"] button`)
    }

    async function remove(index: number, view: OpenRuleView): Promise<void> {
        try {
            rules = await openRulesRemove(index)
        } catch (err) {
            // A rule that's already gone (removed from another window) leaves nothing to do;
            // the change event brings the list in line.
            log.warn('Removing open-with rule {index} did not work: {err}', { index, err })
            return
        }
        announcer?.announce(
            tString('settings.openRules.announce.removed', { extensions: formatExtensions(view.rule.extensions) }),
        )
        // The next rule slid into this slot; land on its Edit, or on "Add a rule…" past the end.
        void focusAfterRender(`[data-edit-index="${String(index)}"] button`)
    }
</script>

{#if offered && shouldShow('row:behavior.openRules')}
    <SectionCard id={OPEN_RULES_ANCHOR_ID} label={tString('settings.openRules.card.title')}>
        <p class="rules-intro">{tString('settings.openRules.intro')}</p>

        {#if rules !== null}
            {#if rules.length === 0 && editing?.index !== null}
                <p class="rules-empty type-hint">{tString('settings.openRules.empty')}</p>
            {/if}

            {#if rules.length > 0}
                <ul class="rules-list" aria-label={tString('settings.openRules.card.title')} bind:this={listElement}>
                    {#each rules as view, index (index)}
                        <li class="rule-row" class:editing={editing?.index === index}>
                            {#if editing?.index === index}
                                <OpenRuleEditor
                                    {index}
                                    initialRule={view.rule}
                                    {rules}
                                    onSaved={handleSaved}
                                    onCancel={closeEditor}
                                />
                            {:else}
                                <span class="rule-icon" aria-hidden="true">
                                    {#if view.icon !== null}
                                        <img src={view.icon} alt="" width="24" height="24" />
                                    {:else}
                                        <Icon name="app-window" size={20} />
                                    {/if}
                                </span>
                                <span class="rule-text" id={rowTextId(index)}>
                                    <span
                                        class="rule-app"
                                        use:tooltip={{ text: view.rule.app.displayName, overflowOnly: true }}
                                        >{view.rule.app.displayName}</span
                                    >
                                    <span class="type-hint">{formatExtensions(view.rule.extensions)}</span>
                                    {#if view.resolvedPath === null}
                                        <span class="rule-missing type-hint">
                                            <Icon name="triangle-alert" size={12} aria-hidden="true" />
                                            <span
                                                >{tString('settings.openRules.appMissing', {
                                                    appName: view.rule.app.displayName,
                                                })}</span
                                            >
                                        </span>
                                    {/if}
                                    <OpenRuleEnterNote
                                        extensions={view.rule.extensions}
                                        appName={view.rule.app.displayName}
                                    />
                                </span>
                                <span class="rule-actions" data-edit-index={index}>
                                    <Button
                                        size="mini"
                                        aria-describedby={rowTextId(index)}
                                        disabled={editing !== null}
                                        onclick={() => {
                                            startEditing(index)
                                        }}>{tString('settings.openRules.edit')}</Button
                                    >
                                    <Button
                                        size="mini"
                                        aria-describedby={rowTextId(index)}
                                        disabled={editing !== null}
                                        onclick={() => void remove(index, view)}
                                        >{tString('settings.openRules.remove')}</Button
                                    >
                                </span>
                            {/if}
                        </li>
                    {/each}
                </ul>
            {/if}

            {#if editing !== null && editing.index === null}
                <OpenRuleEditor index={null} initialRule={null} {rules} onSaved={handleSaved} onCancel={closeEditor} />
            {:else}
                <div class="rules-add" bind:this={addButtonHost}>
                    <Button size="mini" disabled={editing !== null} onclick={startAdding}
                        >{tString('settings.openRules.add')}</Button
                    >
                </div>
            {/if}
        {/if}
        <LiveAnnouncer bind:this={announcer} />
    </SectionCard>
{/if}

<style>
    .rules-intro {
        margin: 0 0 var(--spacing-sm);
        color: var(--color-text-secondary);
    }

    .rules-empty {
        margin: 0 0 var(--spacing-sm);
    }

    .rules-list {
        list-style: none;
        margin: 0 0 var(--spacing-sm);
        padding: 0;
    }

    .rule-row {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        padding: var(--spacing-xs) 0;
        border-bottom: 1px solid var(--color-border-subtle);
    }

    .rule-row:last-child {
        border-bottom: none;
    }

    .rule-row.editing {
        display: block;
    }

    .rule-icon {
        display: flex;
        flex: none;
        align-items: center;
        justify-content: center;
        width: var(--spacing-xl);
        height: var(--spacing-xl);
        color: var(--color-text-tertiary);
    }

    .rule-icon img {
        width: 100%;
        height: 100%;
    }

    .rule-text {
        display: flex;
        flex: 1;
        flex-direction: column;
        min-width: 0;
    }

    .rule-app {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .rule-missing {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xxs);
        color: var(--color-warning-text);
    }

    .rule-actions {
        display: flex;
        flex: none;
        gap: var(--spacing-xs);
    }

    .rules-add {
        display: flex;
    }
</style>
