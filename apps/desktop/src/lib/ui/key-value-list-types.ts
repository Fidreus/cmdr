/**
 * The row type of `KeyValueList.svelte`, in a plain `.ts` module for the reason `text-field-types.ts`
 * gives: a type imported from a `.svelte` file resolves to `any` under the plain-TypeScript lint
 * service, so callers would lose its checking.
 */

/** One row: a name and its value, keyed by a stable `id` the caller mints. */
export interface KeyValueRow {
  id: string
  name: string
  value: string
  /** Shown in an empty value field, like "Saved" for a secret the app won't show back. */
  valuePlaceholder?: string
  /** Why this row can't be used, shown under it and announced with the fields. */
  error?: string
}
