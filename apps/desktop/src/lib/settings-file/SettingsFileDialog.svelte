<script lang="ts">
    /**
     * The one dialog of "Export settings" and "Import settings": what an export wrote, what an import
     * would do (with nothing changed yet), what it did, or why neither happened.
     *
     * On the review nothing is the default button, so a reflex Return imports nothing. While the
     * import runs, the dialog can't be closed or answered twice.
     */
    import { tick } from 'svelte'
    import ModalDialog from '#lib/ui/ModalDialog.svelte'
    import Button from '#lib/ui/Button.svelte'
    import { enterPressesFocusedButton } from '#lib/ui/dialog-keys.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatInteger } from '#lib/intl/number-format.js'
    import { dependOn } from '#lib/utils/reactivity.js'
    import type { SettingsFileView } from './settings-file-flow.svelte'
    import {
        changeGroups,
        countedTitle,
        problemText,
        setYourselfItems,
        skippedItems,
        startsOpen,
        type SummaryGroup,
    } from './settings-file-text'

    interface Props {
        view: SettingsFileView
        onConfirm: () => void
        onClose: () => void
    }

    const { view, onConfirm, onClose }: Props = $props()

    const uid = $props.id()
    const messageId = `${uid}-message`

    const summary = $derived(view.kind === 'review' ? view.summary : null)
    const applying = $derived(view.kind === 'review' && view.applying)

    /** Sits on the dialog's scrim, inside `ModalDialog`'s key handling. */
    let anchor: HTMLElement | undefined = $state()

    // The pressed button goes dead when the import starts, and away when the answer comes, and
    // WebKit then drops focus to the page: Return and Escape would reach nothing.
    $effect(() => {
        dependOn(view.kind, applying)
        void tick().then(() => {
            if (document.activeElement === document.body) anchor?.closest<HTMLElement>('[tabindex="-1"]')?.focus()
        })
    })

    const changes = $derived(summary ? changeGroups(summary) : [])
    const yours = $derived<SummaryGroup>({
        title: tString('settings.settingsFile.setYourself.heading'),
        items: view.kind === 'review' ? setYourselfItems(view.summary, view.appNames) : [],
    })
    const skipped = $derived<SummaryGroup>({
        title: tString('settings.settingsFile.skipped.heading'),
        items: summary ? skippedItems(summary) : [],
    })

    const titleText = $derived.by(() => {
        switch (view.kind) {
            case 'exported':
                return tString('settings.settingsFile.exported.title')
            case 'imported':
                return tString('settings.settingsFile.imported.title')
            case 'problem':
                return view.during === 'export'
                    ? tString('settings.settingsFile.problem.exportTitle')
                    : tString('settings.settingsFile.problem.importTitle')
            case 'review':
                return changes.length > 0
                    ? tString('settings.settingsFile.review.title')
                    : tString('settings.settingsFile.review.nothingTitle')
        }
    })
</script>

{#snippet group(shown: SummaryGroup, open: boolean, note?: string, more = 0)}
    <details class="group" {open}>
        <summary class="type-small-heading">{countedTitle(shown, more)}</summary>
        {#if note}<p class="note">{note}</p>{/if}
        <ul class="items">
            {#each shown.items as item, i (i)}<li>{item}</li>{/each}
        </ul>
    </details>
{/snippet}

{#snippet list(heading: string, items: string[])}
    <h3 class="heading type-small-heading">{heading}</h3>
    <ul class="items">
        {#each items as item, i (i)}<li>{item}</li>{/each}
    </ul>
{/snippet}

<ModalDialog
    titleId="settings-file-title"
    dialogId="settings-file"
    role="alertdialog"
    ariaDescribedby={messageId}
    onclose={onClose}
    containerStyle="width: 480px"
    resizable="horizontal"
>
    {#snippet title()}<span bind:this={anchor}>{titleText}</span>{/snippet}

    {#if view.kind === 'exported'}
        <p class="message" id={messageId}>{tString('settings.settingsFile.exported.message')}</p>
        <p class="path type-caption">{view.path}</p>
        <p class="note">{tString('settings.settingsFile.exported.note')}</p>
        {#if view.themesLeftOut.length > 0}
            {@render list(tString('settings.settingsFile.exported.themesLeftOut'), view.themesLeftOut)}
        {/if}
    {:else if view.kind === 'imported'}
        <p class="message" id={messageId}>{tString('settings.settingsFile.imported.message')}</p>
        <p class="path type-caption">{view.backupFolder}</p>
        {#if view.newServers}
            <p class="note">{tString('settings.settingsFile.imported.servers')}</p>
        {/if}
    {:else if view.kind === 'problem'}
        <p class="message" id={messageId}>{problemText(view.problem)}</p>
    {:else if summary}
        <p class="message" id={messageId}>
            {changes.length > 0
                ? tString('settings.settingsFile.review.message')
                : tString('settings.settingsFile.review.nothingMessage')}
        </p>
        {#each changes as change (change.title)}
            {@render group(change, startsOpen(change, changes.length))}
        {/each}
        {#if summary.alreadyHere > 0}
            <p class="note already-here">
                {tString('settings.settingsFile.review.alreadyHere', {
                    count: summary.alreadyHere,
                    countText: formatInteger(summary.alreadyHere),
                })}
            </p>
        {/if}
        {#if yours.items.length > 0}
            {@render group(yours, startsOpen(yours, 0), tString('settings.settingsFile.setYourself.note'))}
        {/if}
        {#if skipped.items.length > 0}
            <!-- The last line of a long one says how many more there are, so it isn't an item itself. -->
            {@render group(
                skipped,
                changes.length === 0,
                undefined,
                summary.moreSkipped > 0 ? summary.moreSkipped - 1 : 0,
            )}
        {/if}
        {#if changes.length > 0}
            <details class="group">
                <summary class="type-small-heading">{tString('settings.settingsFile.review.backupHeading')}</summary>
                <p class="note">{tString('settings.settingsFile.review.backupNote')}</p>
                <p class="path type-caption">{summary.backupFolder}</p>
            </details>
        {/if}
    {/if}

    {#snippet footer()}
        {#if view.kind === 'review' && changes.length > 0}
            <Button variant="secondary" autoFocus={enterPressesFocusedButton()} disabled={applying} onclick={onClose}>
                {tString('settings.settingsFile.cancel')}
            </Button>
            <Button variant="primary" disabled={applying} onclick={onConfirm}>
                {applying ? tString('settings.settingsFile.importing') : tString('settings.settingsFile.confirm')}
            </Button>
        {:else}
            <Button variant="primary" isDefault autoFocus={enterPressesFocusedButton()} onclick={onClose}>
                {tString('settings.settingsFile.close')}
            </Button>
        {/if}
    {/snippet}
</ModalDialog>

<style>
    .message,
    .note,
    .path {
        margin: 0;
    }

    .message {
        color: var(--color-text-primary);
    }

    .note {
        color: var(--color-text-secondary);
    }

    .path + .note,
    .already-here {
        margin-top: var(--spacing-md);
    }

    .group {
        margin-top: var(--spacing-md);
    }

    .group summary {
        user-select: none;
    }

    .group > :not(summary) {
        margin-top: var(--spacing-xs);
    }

    .heading {
        margin: var(--spacing-lg) 0 var(--spacing-xs);
    }

    .items {
        margin: 0;
        padding-left: var(--spacing-lg);
        color: var(--color-text-secondary);
        overflow-wrap: anywhere;
    }

    /* A path is the whole point of its line, so it wraps rather than truncating. */
    .path {
        margin-top: var(--spacing-xs);
        font-family: var(--font-mono);
        overflow-wrap: anywhere;
        user-select: text;
    }
</style>
