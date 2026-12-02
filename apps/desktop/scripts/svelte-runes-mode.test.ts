import { describe, expect, it } from 'vitest'
import { compile } from 'svelte/compiler'
import { LEGACY_FLAG_MODULE, refuseLegacyComponents, runesForOwnSource } from './svelte-runes-mode.ts'

const ownSourceDir = '/repo/apps/desktop/src/'
const ownFile = '/repo/apps/desktop/src/lib/A.svelte'
const libraryFile = '/repo/node_modules/lib/A.svelte'
const runes = runesForOwnSource(ownSourceDir)

/** A component with no rune in it: Svelte would infer legacy mode for it on its own. */
const runeLessComponent = '<p>Hello</p>'

/** What the Svelte plugin hands later plugins: the component compiled with our compiler options. */
function compiled(filename: string, source: string): string {
  return compile(source, { filename, runes, generate: 'client' }).js.code
}

/** Runs the plugin's `transform` the way Vite does, with `this.error` throwing. */
function transform(code: string, id: string): unknown {
  const plugin = refuseLegacyComponents(ownSourceDir)
  const hook = plugin.transform as (this: { error: (message: string) => never }, code: string, id: string) => unknown
  return hook.call(
    {
      error: (message: string) => {
        throw new Error(message)
      },
    },
    code,
    id,
  )
}

describe('runesForOwnSource', () => {
  it('forces runes mode on our own components', () => {
    expect(runes({ filename: '/repo/apps/desktop/src/lib/ui/Toast.svelte' })).toBe(true)
  })

  it('leaves third-party and virtual components to Svelte inference', () => {
    expect(runes({ filename: '/repo/node_modules/@ark-ui/svelte/dist/Thing.svelte' })).toBeUndefined()
    expect(runes({ filename: '/repo/apps/desktop/src/node_modules/x/Thing.svelte' })).toBeUndefined()
    expect(runes({ filename: '~icons/lucide/x.svelte' })).toBeUndefined()
    expect(runes({ filename: '/repo/apps/desktop/src-tauri/Thing.svelte' })).toBeUndefined()
  })

  it('accepts a Windows path', () => {
    const windowsRunes = runesForOwnSource('C:\\repo\\apps\\desktop\\src')
    expect(windowsRunes({ filename: 'C:\\repo\\apps\\desktop\\src\\lib\\A.svelte' })).toBe(true)
  })

  it('compiles a rune-less component of ours in runes mode, and a library one as legacy', () => {
    expect(compiled(ownFile, runeLessComponent)).not.toContain(LEGACY_FLAG_MODULE)
    expect(compiled(libraryFile, runeLessComponent)).toContain(LEGACY_FLAG_MODULE)
  })
})

describe('refuseLegacyComponents', () => {
  it.each([
    ['plainly', '<svelte:options runes={false} />\n<p>Hi</p>'],
    ['with spaces', '<svelte:options runes={ false } />\n<p>Hi</p>'],
    ['beside other options', '<svelte:options namespace="html" runes={false}/>\n<p>Hi</p>'],
    ['across lines', '<svelte:options\n  runes={\n    false\n  }\n/>\n<p>Hi</p>'],
  ])('fails the build of our component that opts out of runes mode %s', (_label, source) => {
    expect(() => transform(compiled(ownFile, source), ownFile)).toThrow(/compiled as a legacy component/)
  })

  it.each([
    ['a rune-less component', ownFile, compiled(ownFile, runeLessComponent)],
    ['an explicit runes component', ownFile, compiled(ownFile, '<svelte:options runes />\n<p>Hi</p>')],
    ['a legacy library component', libraryFile, compiled(libraryFile, runeLessComponent)],
    ['a CSS twin module', `${ownFile}?svelte&type=style&lang.css`, `/* ${LEGACY_FLAG_MODULE} */`],
  ])('lets %s through', (_label, id, code) => {
    expect(transform(code, id)).toBeNull()
  })
})
