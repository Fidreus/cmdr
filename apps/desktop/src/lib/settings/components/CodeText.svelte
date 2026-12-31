<!--
  A settings sentence whose `backticked` parts are something to type or a name on disk (`cmdr mcp`, `.git`), drawn as
  code without the backticks. For copy that has to stay a plain string, since search indexes it and a tooltip shows it;
  a message with other markup goes through `<Trans>`.
-->
<script lang="ts">
    interface Props {
        text: string
    }

    const { text }: Props = $props()

    /** Every odd part stood between two backticks. A lone one stays as it's written. */
    const parts = $derived(text.split(/`([^`]+)`/))
</script>

{#each parts as part, i (i)}{#if i % 2 === 1}<code>{part}</code>{:else}{part}{/if}{/each}

<style>
    code {
        font-family: var(--font-mono);
    }
</style>
