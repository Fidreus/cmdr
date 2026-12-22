// A pointer, so oxlint resolves the config's globs from here. Edit `eslint-plugins/oxlint-type-aware.js`:
// this file is in neither the check runner's inputs nor CI's `svelte` filter, which cover that folder.
// ❌ Don't rename it to `oxlint.config.js`: oxlint loads that name by itself, so the import-cycles lane
// would run these rules too.
export { default } from './eslint-plugins/oxlint-type-aware.js'
