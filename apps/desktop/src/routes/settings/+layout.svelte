<!--
  The settings window uses the root layout (CSS + logger), plus a `ToastContainer` so toasts added
  by `addToast(...)` from a section (the media index reclaim results, the AI key notice, a file
  picker macOS refused to show) actually render in this window. Without one, each was a silent no-op.
-->
<script lang="ts">
    import type { Snippet } from 'svelte'
    import ToastContainer from '#lib/ui/toast/ToastContainer.svelte'

    const { children }: { children?: Snippet } = $props()
</script>

{@render children?.()}
<ToastContainer />
