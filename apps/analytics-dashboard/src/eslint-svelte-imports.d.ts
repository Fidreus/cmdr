/**
 * How typed ESLint types a `.svelte` import, owned here instead of borrowed from the installed Svelte package.
 *
 * TypeScript can't read a `.svelte` file, so ESLint's program (TS 6, through typescript-eslint) types each component
 * import through an ambient module. Svelte ships one (`declare module '*.svelte'` in `svelte/types/index.d.ts`), but
 * `svelte-check --tsgo` on TS 7.1 blanks it in `node_modules` on every run, so a missing component import is an error
 * in ITS program. Borrowing it made `dashboard-eslint` (and the desktop's typed lanes) report `no-unsafe-*` errors
 * after any svelte-check run in the same checkout.
 *
 * These copy Svelte's declaration (with type-only imports) under the three specifier shapes the app imports components
 * by. TypeScript picks the matching pattern with the longest prefix, so they win over Svelte's `*.svelte` whether
 * it's blanked or not, and ESLint's findings stay the same either way. A new shape (say `$lib/`) would fall back to
 * Svelte's, and its `no-unsafe-*` errors would show up after the next svelte-check run: add it here.
 *
 * ❌ Keep this file out of svelte-check's program (`tsconfig.svelte-check.json` excludes it): there it would type a
 * missing component import as a component instead of reporting it. Why and the evidence:
 * `scripts/check/checks/DETAILS.md` § "svelte-check runs on TS 7 with a TS 6 backstop". The desktop app carries the
 * same file.
 */

declare module './*.svelte' {
  import type { SvelteComponent } from 'svelte'
  import type { LegacyComponentType } from 'svelte/legacy'
  const Comp: LegacyComponentType
  type Comp = SvelteComponent
  export default Comp
}

declare module '../*.svelte' {
  import type { SvelteComponent } from 'svelte'
  import type { LegacyComponentType } from 'svelte/legacy'
  const Comp: LegacyComponentType
  type Comp = SvelteComponent
  export default Comp
}

declare module '#lib/*.svelte' {
  import type { SvelteComponent } from 'svelte'
  import type { LegacyComponentType } from 'svelte/legacy'
  const Comp: LegacyComponentType
  type Comp = SvelteComponent
  export default Comp
}
