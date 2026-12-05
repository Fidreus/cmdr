import { RuleTester } from 'eslint'
import { describe, expect, it } from 'vitest'
import * as svelteParser from 'svelte-eslint-parser'
import rule, {
  NON_USER_PLACEHOLDERS,
  REDACTED_PLACEHOLDERS,
  isIdentityShaped,
} from './no-unredacted-log-placeholder.js'

const ruleTester = new RuleTester({
  languageOptions: { ecmaVersion: 'latest', sourceType: 'module' },
})

const svelteRuleTester = new RuleTester({
  languageOptions: { parser: svelteParser, ecmaVersion: 'latest', sourceType: 'module' },
})

describe('no-unredacted-log-placeholder tables', () => {
  it('reads the bridge map itself, so the two cannot drift', () => {
    // `selectName` is the cr#142 leak: the rule knows it's redacted only because the bridge does.
    expect(REDACTED_PLACEHOLDERS.has('selectName')).toBe(true)
    expect(REDACTED_PLACEHOLDERS.has('path')).toBe(true)
  })

  it('gives every allowlisted placeholder a real reason', () => {
    for (const [name, reason] of Object.entries(NON_USER_PLACEHOLDERS)) {
      expect(reason.trim().length, name).toBeGreaterThan(10)
    }
  })

  it('never allowlists a name the bridge already redacts', () => {
    for (const name of Object.keys(NON_USER_PLACEHOLDERS)) {
      expect(REDACTED_PLACEHOLDERS.has(name), name).toBe(false)
    }
  })

  it('only allowlists names the rule would otherwise flag', () => {
    for (const name of Object.keys(NON_USER_PLACEHOLDERS)) {
      expect(isIdentityShaped(name), name).toBe(true)
    }
  })

  it('treats suffixes and exact names as identity-shaped, and leaves look-alikes alone', () => {
    for (const name of ['path', 'name', 'dir', 'sourcePath', 'targetDir', 'itemName', 'remoteHost', 'volId']) {
      expect(isIdentityShaped(name), name).toBe(true)
    }
    // Text a user typed: a search, a query, a field's contents.
    for (const name of ['query', 'searchQuery', 'search', 'text', 'searchText', 'term', 'searchTerm']) {
      expect(isIdentityShaped(name), name).toBe(true)
    }
    // `url` is out on purpose: the backend redactor rewrites every URL in free text.
    for (const name of ['count', 'pathsNoun', 'rename', 'direction', 'nameless', 'pathological', 'error', 'url']) {
      expect(isIdentityShaped(name), name).toBe(false)
    }
    for (const name of ['queryLength', 'context', 'textSize', 'searchVisible', 'determined']) {
      expect(isIdentityShaped(name), name).toBe(false)
    }
  })
})

ruleTester.run('no-unredacted-log-placeholder', rule, {
  valid: [
    // Names from the bridge's map are marked, so a report hashes them.
    `const log = getAppLogger('x')
     log.debug('loadDirectory called: {selectName}', { selectName })`,
    `const log = getAppLogger('x')
     log.warn('Could not list {path} on {volumeId}', { path, volumeId })`,
    // Not identity-shaped at all.
    `const log = getAppLogger('x')
     log.info('Loaded {count} items in {ms} ms', { count, ms })`,
    // An allowlisted non-user value.
    `const log = getAppLogger('x')
     log.info('Event {eventName} fired', { eventName })`,
    // Not an app logger: `console` really prints, and nothing here goes through the bridge.
    `console.error('Could not list {sourcePath}', { sourcePath })`,
    // A template literal with no identity-shaped splice.
    "const log = getAppLogger('x')\n log.warn(`tab ${tabId} not found in ${pane} pane`)",
  ],
  invalid: [
    // cr#142's shape: an identity-shaped placeholder the bridge doesn't know passes through raw.
    {
      code: `const log = getAppLogger('x')
             log.debug('loadDirectory called: {itemName}', { itemName })`,
      errors: [{ messageId: 'unredacted', data: { name: 'itemName' } }],
    },
    {
      code: `const log = getAppLogger('x')
             log.warn('Could not read {sourcePath}', { sourcePath })`,
      errors: [{ messageId: 'unredacted', data: { name: 'sourcePath' } }],
    },
    {
      code: `const log = getAppLogger('x')
             log.info('Connecting to {smbHost}', { smbHost })`,
      errors: [{ messageId: 'unredacted', data: { name: 'smbHost' } }],
    },
    // Typed text: the settings search logged its query this way.
    {
      code: `const log = getAppLogger('x')
             log.debug('Search query changed: {query}', { query })`,
      errors: [{ messageId: 'unredacted', data: { name: 'query' } }],
    },
    // Nested access names the whole `entry.path`, which no map entry matches.
    {
      code: `const log = getAppLogger('x')
             log.warn('Skipped {entry.path}', { entry })`,
      errors: [{ messageId: 'nested', data: { name: 'entry.path' } }],
    },
    // The bridge's placeholder scan skips a padded placeholder, so the whole line goes out raw.
    {
      code: `const log = getAppLogger('x')
             log.warn('Could not read { path }', { path })`,
      errors: [{ messageId: 'padded', data: { name: 'path' } }],
    },
    // `{*}` renders the bag as one value, never looked up in the table, so even a listed key leaks.
    {
      code: `const log = getAppLogger('x')
             log.info('State: {*}', { folderName, targetPath, count })`,
      errors: [
        { messageId: 'bag', data: { name: 'folderName' } },
        { messageId: 'bag', data: { name: 'targetPath' } },
      ],
    },
    // Spliced into a template literal: no placeholder, no marking.
    {
      code: "const log = getAppLogger('x')\n log.warn(`Could not read ${sourcePath}`)",
      errors: [{ messageId: 'spliced', data: { name: 'sourcePath' } }],
    },
    {
      code: "const log = getAppLogger('x')\n log.warn(`Could not read ${entry.name}`)",
      errors: [{ messageId: 'spliced', data: { name: 'name' } }],
    },
    // Two leaks in one call, each reported once.
    {
      code: `const log = getAppLogger('x')
             log.error('Copy {fromPath} to {toPath} refused', { fromPath, toPath })`,
      errors: [
        { messageId: 'unredacted', data: { name: 'fromPath' } },
        { messageId: 'unredacted', data: { name: 'toPath' } },
      ],
    },
  ],
})

svelteRuleTester.run('no-unredacted-log-placeholder (svelte)', rule, {
  valid: [
    {
      code: `<script lang="ts">
               const log = getAppLogger('x')
               function go() { log.info('Opened {path}', { path }) }
             </script>`,
      filename: 'src/lib/whatever/Thing.svelte',
    },
  ],
  invalid: [
    {
      code: `<script lang="ts">
               const log = getAppLogger('x')
               function go() { log.info('Opened {shareName}', { shareName }) }
             </script>`,
      filename: 'src/lib/whatever/Thing.svelte',
      errors: [{ messageId: 'unredacted', data: { name: 'shareName' } }],
    },
  ],
})
