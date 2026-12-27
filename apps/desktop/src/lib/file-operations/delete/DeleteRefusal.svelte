<script lang="ts">
    /**
     * What the delete dialog says in place of its whole confirm UI when it won't go on: the home
     * folder, or a folder holding it, folders that may be links with the direct connection
     * switched off, and items holding folders that take no changes from us. The backend refuses
     * the delete itself too.
     */
    import Icon from '#lib/ui/Icon.svelte'
    import type { FriendlyErrorMessage } from '../transfer/transfer-error-messages'

    interface Props {
        /** The same words the error dialog shows for a start that skipped this dialog. */
        text: FriendlyErrorMessage
        why: 'homeFolder' | 'hiddenLinks' | 'notWritable'
    }

    const { text, why }: Props = $props()

    const looks = {
        homeFolder: { icon: 'house', testId: 'delete-home-folder-refusal' },
        hiddenLinks: { icon: 'link', testId: 'delete-hidden-links-refusal' },
        notWritable: { icon: 'lock', testId: 'delete-blocked' },
    } as const
    const look = $derived(looks[why])
</script>

<div
    class="refusal"
    role="alert"
    data-test={look.testId}
>
    <span class="refusal-icon" aria-hidden="true">
        <Icon name={look.icon} size={18} />
    </span>
    <div id="delete-refusal-text" class="refusal-text">
        {#if why === 'hiddenLinks'}<p><strong>{text.title}</strong></p>{/if}
        <!-- eslint-disable-next-line svelte/no-at-html-tags -- Built by homeFolderMessage, hiddenLinksMessage, or foldersNotWritableMessage from the catalog, every path and name escaped; no other input. -->
        <p>{@html text.message}</p>
        <!-- eslint-disable-next-line svelte/no-at-html-tags -- Catalog text only. -->
        <p>{@html text.suggestion}</p>
    </div>
</div>

<style>
    .refusal {
        display: flex;
        align-items: flex-start;
        gap: var(--spacing-sm);
    }

    .refusal-icon {
        flex-shrink: 0;
        color: var(--color-text-secondary);
        margin-top: 1px;
    }

    .refusal-text {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
    }

    .refusal-text p {
        margin: 0;
        color: var(--color-text-primary);
    }
</style>
