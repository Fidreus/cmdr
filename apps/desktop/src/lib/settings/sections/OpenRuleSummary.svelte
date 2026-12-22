<script lang="ts">
    /**
     * What one rule says, in its row of the "Apps for file types" card (`OpenRulesCard.svelte`):
     * the extensions, wrapped in full, then the app for each role the rule has one for. Under
     * them, a line per app that's gone, and where Enter browses inside the rule's types instead
     * of opening them, a note with Open in app's key (`OpenRuleEnterNote.svelte`). That note is
     * about Enter, so only a rule with an Open app gets it.
     */
    import type { Snippet } from 'svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { MessageKey } from '#lib/intl/keys.gen.js'
    import type { OpenRuleView, RuleRole } from '#lib/tauri-commands/index.js'
    import {
        formatExtensions,
        missingRuleApps,
        ruleAppKey,
        ruleApps,
        type RuleRoleApp,
    } from '#lib/open-rules/rule-editor-model.js'
    import OpenRuleEnterNote from './OpenRuleEnterNote.svelte'

    interface Props {
        view: OpenRuleView
        /** Lets the row's buttons say which rule they act on. */
        id: string
    }

    const { view, id }: Props = $props()

    const ROLE_LABELS: Record<RuleRole, MessageKey> = {
        open: 'settings.openRules.role.open',
        view: 'settings.openRules.role.view',
        edit: 'settings.openRules.role.edit',
    }
</script>

{#snippet appWithIcon({ app, icon }: RuleRoleApp, children: Snippet)}
    <!-- The tag has no inner text, so `children` renders nothing; kept for the tag-handler signature. -->
    {@render children()}<span class="rule-app"
        ><span class="rule-app-icon" aria-hidden="true"
            >{#if icon !== null}<img src={icon} alt="" width="16" height="16" />{:else}<Icon
                    name="app-window"
                    size={16}
                />{/if}</span
        >{app.displayName}</span
    >
{/snippet}

<div class="rule-summary" {id}>
    <span class="rule-extensions">{formatExtensions(view.rule.extensions)}</span>
    <span class="rule-apps type-hint">
        {#each ruleApps(view) as roleApp, i (roleApp.role)}
            {#snippet app(children: Snippet)}{@render appWithIcon(roleApp, children)}{/snippet}
            {#if i > 0}<span aria-hidden="true">·</span>{/if}
            <span class="rule-role"
                ><Trans
                    key="settings.openRules.appForRole"
                    params={{ role: tString(ROLE_LABELS[roleApp.role]) }}
                    snippets={{ app }}
                /></span
            >
        {/each}
    </span>
    {#each missingRuleApps(view) as app (ruleAppKey(app))}
        <span class="rule-missing type-hint">
            <Icon name="triangle-alert" size={12} aria-hidden="true" />
            <span>{tString('settings.openRules.appMissing', { appName: app.displayName })}</span>
        </span>
    {/each}
    {#if view.rule.open !== null}
        <OpenRuleEnterNote extensions={view.rule.extensions} appName={view.rule.open.displayName} />
    {/if}
</div>

<style>
    .rule-summary {
        display: flex;
        flex: 1;
        flex-direction: column;
        gap: var(--spacing-xxs);
        min-width: 0;
    }

    .rule-extensions {
        overflow-wrap: anywhere;
    }

    .rule-apps {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 0 var(--spacing-xs);
    }

    .rule-role,
    .rule-app {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        min-width: 0;
        overflow-wrap: anywhere;
    }

    .rule-app-icon {
        display: inline-flex;
        flex: none;
    }

    .rule-missing {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        color: var(--color-warning-text);
    }
</style>
