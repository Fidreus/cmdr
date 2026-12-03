<!--
  Test-only toast body: two action buttons in one `ToastActions` row, written in macOS order
  (dismissive first, primary last), the shape every multi-button toast has. The test names them.
-->
<script lang="ts">
    import ToastActions from './ToastActions.svelte'

    interface Props {
        dismissive: string
        affirmative: string
    }

    const { dismissive, affirmative }: Props = $props()
</script>

<ToastActions>
    <button type="button" id="dismissive">{dismissive}</button>
    <button type="button" id="affirmative">{affirmative}</button>
</ToastActions>
