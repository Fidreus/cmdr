<script lang="ts">
    /**
     * The escape-key hint under an archive Enter row: which key does what the row's setting
     * doesn't (`archive-enter-hint.ts` picks the message). Live on both inputs: the row's
     * setting and the two commands' keys, so a rebind or a removed key shows at once.
     */
    import type { Snippet } from 'svelte'
    import { onMount } from 'svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import ShortcutChip from '#lib/ui/ShortcutChip.svelte'
    import { commandHasShortcut } from '#lib/shortcuts/reactive-shortcuts.svelte.js'
    import { getSetting, onSpecificSettingChange } from '#lib/settings/settings-store.js'
    import {
        isEnterAction,
        type ArchiveEnterSettingId,
        type EnterAction,
    } from '#lib/file-explorer/pane/opening/archive-enter-policy.js'
    import { archiveEnterHint, type ArchiveEnterHint } from './archive-enter-hint'
    import type { MessageKey } from '#lib/intl/keys.gen.js'

    const HINT_KEYS: Record<NonNullable<ArchiveEnterHint>, MessageKey> = {
        openInstead: 'settings.archives.hint.openInstead',
        browseInstead: 'settings.archives.hint.browseInstead',
        both: 'settings.archives.hint.both',
    }

    interface Props {
        /** The row's setting. */
        id: ArchiveEnterSettingId
    }

    const { id }: Props = $props()

    function read(): EnterAction {
        const value: unknown = getSetting(id)
        return isEnterAction(value) ? value : 'ask'
    }

    let action = $state(read())
    onMount(() => onSpecificSettingChange(id, () => (action = read())))

    const hint = $derived(
        archiveEnterHint(action, {
            openInDefaultApp: commandHasShortcut('nav.openInDefaultApp'),
            browseInside: commandHasShortcut('nav.browseInside'),
        }),
    )
</script>

{#snippet openChip(children: Snippet)}
    <!-- The tag has no inner text, so `children` renders nothing; kept for the tag-handler signature. -->
    {@render children()}<ShortcutChip commandId="nav.openInDefaultApp" clickable={false} />
{/snippet}
{#snippet browseChip(children: Snippet)}
    {@render children()}<ShortcutChip commandId="nav.browseInside" clickable={false} />
{/snippet}

{#if hint}
    <span data-archive-enter-hint={hint}>
        <Trans key={HINT_KEYS[hint]} snippets={{ openKey: openChip, browseKey: browseChip }} />
    </span>
{/if}
