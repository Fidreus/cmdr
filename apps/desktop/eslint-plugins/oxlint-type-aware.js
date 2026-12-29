/**
 * oxlint's config for the type-aware `@typescript-eslint` rules on `.ts` files; ESLint runs everything
 * else. The rules come from `type-aware-rules.js`, shared with `eslint.config.js`. Run it with
 * `pnpm lint:types`, which also pins the backend. Why the split, and why tsgolint:
 * `scripts/check/checks/DETAILS.md` § "oxlint runs the type-aware rules on `.ts` files".
 *
 * Its globs are relative to `apps/desktop`: oxlint resolves them from the folder of the config file
 * it's given, which is the pointer `../oxlint.type-aware.config.js`.
 */
import { lintIgnores, oxlintTypeAwareRules, testFiles, toOxlintRules, typeAwareTestRules } from './type-aware-rules.js'

export default {
  plugins: ['typescript'],
  // Only the rules below: every other rule is ESLint's.
  categories: { correctness: 'off' },
  options: {
    typeAware: true,
    // Each linter judges its own comments: `oxlint-disable` here, `eslint-disable` in ESLint. So a
    // stale one is reported by whichever linter runs the rule, and neither calls the other's unused.
    respectEslintDisableDirectives: false,
    reportUnusedDisableDirectives: 'error',
  },
  // `.svelte` and JS files: typed ESLint covers the first, no type-aware rule ever ran on the second.
  ignorePatterns: [...lintIgnores, '**/*.svelte', '**/*.js', '**/*.mjs', '**/*.cjs'],
  rules: toOxlintRules(oxlintTypeAwareRules),
  overrides: [{ files: testFiles, rules: toOxlintRules(typeAwareTestRules) }],
}
