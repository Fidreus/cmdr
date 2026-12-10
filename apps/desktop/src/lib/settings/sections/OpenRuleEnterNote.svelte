<script lang="ts">
    /**
     * The line under a rule in the "Apps for file types" card when Enter browses inside some of
     * its types (`.zip` set to Browse): Enter doesn't reach the rule there, so it names the key
     * that does open them (Open in app). Renders nothing when Enter opens every type the rule
     * names. Live on the Enter settings and on the key, like `ArchiveEnterHint`.
     */
    import type { Snippet } from 'svelte'
    import { onMount } from 'svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import ShortcutChip from '#lib/ui/ShortcutChip.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { commandHasShortcut } from '#lib/shortcuts/reactive-shortcuts.svelte.js'
    import { onSpecificSettingChange } from '#lib/settings/settings-store.js'
    import { ARCHIVE_ENTER_FORMATS } from '#lib/file-explorer/pane/opening/archive-enter-policy.js'
    import { formatExtensions } from '#lib/open-rules/rule-editor-model.js'
    import { extensionsEnterBrowses, liveEnterBehavior } from '#lib/open-rules/enter-browses.js'

    interface Props {
        /** The rule's extensions, no dot. */
        extensions: readonly string[]
        /** The rule's app, as the rule saved its name. */
        appName: string
    }

    const { extensions, appName }: Props = $props()

    let behavior = $state(liveEnterBehavior())
    onMount(() => {
        const stops = ARCHIVE_ENTER_FORMATS.map((format) =>
            onSpecificSettingChange(format.settingId, () => (behavior = liveEnterBehavior())),
        )
        return () => {
            for (const stop of stops) stop()
        }
    })

    const browsing = $derived(extensionsEnterBrowses(extensions, behavior))
    const hasKey = $derived(commandHasShortcut('nav.openInDefaultApp'))
</script>

{#snippet openChip(children: Snippet)}
    <!-- The tag has no inner text, so `children` renders nothing; kept for the tag-handler signature. -->
    {@render children()}<ShortcutChip commandId="nav.openInDefaultApp" clickable={false} />
{/snippet}

{#if browsing.length > 0}
    <span class="type-hint" data-open-rule-enter-note>
        {#if hasKey}
            <Trans
                key="settings.openRules.enterBrowses"
                params={{ extensions: formatExtensions(browsing), appName }}
                snippets={{ openKey: openChip }}
            />
        {:else}
            {tString('settings.openRules.enterBrowsesWithoutKey', { extensions: formatExtensions(browsing), appName })}
        {/if}
    </span>
{/if}
