/**
 * A nullable dialog slot, as last shown: `current` reads the live slot while it's set, and the last non-null value
 * once it clears, until one `setTimeout(0)` after that, when it lets go (a held value can be a 50,000-path selection).
 *
 * Feed a slot-fed dialog from `current` inside the host's `{#if slot}`. When a close nulls the slot, a portaled part of
 * the dialog (Ark's `Portal`, so every `Select`, `Combobox`, and open `Menu`) can re-run before the `{#if}` tears the
 * dialog down (svelte 5.58.1+, sveltejs/svelte#19526), and a prop getter reading `slot.field` would throw into the
 * `DialogBoundary`. Reading through `current` returns the last props instead. `DETAILS.md` § "A slot-fed dialog holds
 * its last props".
 *
 * Call it during component init: it owns an `$effect`. A getter, ❌ not a `$derived`: a derived would cache the held
 * value past the release.
 */
export function heldSlot<T>(read: () => T | null | undefined): { readonly current: T | null } {
  let last: T | null = null

  $effect(() => {
    const value = read()
    if (value != null) {
      last = value
      return
    }
    const release = setTimeout(() => {
      if (read() == null) last = null
    }, 0)
    return () => {
      clearTimeout(release)
    }
  })

  return {
    get current(): T | null {
      const value = read()
      if (value != null) last = value
      return last
    },
  }
}
