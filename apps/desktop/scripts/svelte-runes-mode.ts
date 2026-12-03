/**
 * Compiles every one of our own `.svelte` components in runes mode, so none can run in legacy mode.
 *
 * Why: in Svelte 5 a component with no rune in it (`$props`, `$state`, ...) compiles as a LEGACY
 * component, and loading even one flips Svelte's global legacy flag, which changes effect
 * scheduling for the whole app. See `src/DETAILS.md` § "Runes mode everywhere".
 *
 * Two halves, both wired into `vite.config.js` and `vitest.config.ts` (so the app build, `pnpm dev`,
 * and the Vitest suite all get them):
 *
 * - `runesForOwnSource` is Svelte's `compilerOptions.runes` (it takes a function of the filename):
 *   `true` under `src/`, `undefined` (Svelte's per-file inference) everywhere else, so third-party
 *   components in `node_modules` and `unplugin-icons`' virtual `~icons/*` ones compile as their
 *   authors intended.
 * - `refuseLegacyComponents` is a Vite plugin that reads the COMPILED output of each of our
 *   components and fails the build if it imports `svelte/internal/flags/legacy`, the module that
 *   flips the flag. It judges the result, ❌ not the source, so every route into legacy mode trips
 *   it: a `<svelte:options runes={false} />` (which beats the compiler option), however it's
 *   spelled, and any future one.
 */

import type { Plugin } from 'vite'

/** The module Svelte's compiled output imports only for a legacy component. */
export const LEGACY_FLAG_MODULE = 'svelte/internal/flags/legacy'

/** Forward slashes, so the prefix check also holds on Windows. */
function toPosix(path: string): string {
  return path.replaceAll('\\', '/')
}

/** Whether `filename` is one of our components under `ownSourceDir`, outside any `node_modules`. */
function isOwnSource(filename: string, ownSourceDir: string): boolean {
  const file = toPosix(filename)
  const dir = toPosix(ownSourceDir).replace(/\/?$/, '/')
  return file.startsWith(dir) && !file.includes('/node_modules/')
}

/** Builds `compilerOptions.runes`: forced on for `ownSourceDir`, inferred elsewhere. */
export function runesForOwnSource(ownSourceDir: string): (options: { filename: string }) => boolean | undefined {
  return ({ filename }) => (isOwnSource(filename, ownSourceDir) ? true : undefined)
}

/**
 * Builds the plugin that fails the build on any of our components compiled as legacy. Runs after
 * the Svelte plugin (`enforce: 'post'`), on the component's JS module itself: a bare `.svelte` id,
 * not its `?svelte&type=style` CSS twin.
 */
export function refuseLegacyComponents(ownSourceDir: string): Plugin {
  return {
    name: 'cmdr-refuse-legacy-components',
    enforce: 'post',
    transform(code, id) {
      if (!id.endsWith('.svelte') || !isOwnSource(id, ownSourceDir) || !code.includes(LEGACY_FLAG_MODULE)) return null
      this.error(
        `${id} compiled as a legacy component (it imports ${LEGACY_FLAG_MODULE}), most likely through ` +
          '`<svelte:options runes={false} />`. Every Cmdr component compiles in runes mode: one legacy component ' +
          'flips Svelte into legacy effect scheduling for the whole app. Port it to runes instead ' +
          '(src/DETAILS.md § "Runes mode everywhere").',
      )
    },
  }
}
