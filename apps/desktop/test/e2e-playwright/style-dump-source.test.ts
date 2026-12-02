import { describe, expect, it } from 'vitest'
import {
  buildHashIndex,
  canonicalSelector,
  indexSourceDeclarations,
  mapPart,
  stripGlobal,
  svelteHashFor,
  type SourceIndex,
} from './style-dump-source.js'
import { RedundancyLedger, stateVariantOf } from './style-dump-redundancy.js'
import type { DeclarationProbe } from './style-dump-probe.js'

describe('svelteHashFor', () => {
  it('matches the hash the production build gave this component (filename-based)', () => {
    // Read off a real `pnpm test:e2e:playwright:build` bundle, 2026-12-02: `.reason.svelte-1qobyb3`.
    expect(svelteHashFor('src/lib/updates/MoveToApplicationsDialog.svelte')).toBe('svelte-1qobyb3')
  })
})

describe('selector canonicalization', () => {
  it('meets the scoped, minified CSSOM form and the source form in the middle', () => {
    expect(canonicalSelector('.a.svelte-x1 > .b:where(.svelte-x1)')).toBe(canonicalSelector('.a >  .b'))
    expect(canonicalSelector('.row.svelte-x1 .name')).toBe(canonicalSelector('.row :global(.name)'))
    expect(canonicalSelector('[type="text"]')).toBe(canonicalSelector("[type='text']"))
  })

  it('unwraps nested :global() and drops bare :global', () => {
    expect(stripGlobal(':global(.a :not(.b)) .c')).toBe('.a :not(.b) .c')
    expect(stripGlobal(':global .x')).toBe(' .x')
  })
})

describe('indexSourceDeclarations', () => {
  const source = [
    '<div class="a"></div>',
    '<style>',
    '    .a, .b { color: red; font: inherit; font-size: 12px !important; }',
    '    @media (max-width: 600px) {',
    '        .a { font-weight: 600; }',
    '    }',
    '</style>',
  ].join('\n')

  it('finds each type declaration with exact offsets, media, and the rule around it', () => {
    const decls = indexSourceDeclarations('src/lib/test_component.svelte', source)
    expect(decls.map((d) => `${d.selector}|${d.property}|${d.value}|${d.media}`)).toEqual([
      '.a, .b|color|red|',
      '.a, .b|font-size|12px|',
      '.a|font-weight|600|@media(max-width:600px)',
    ])
    const size = decls[1]
    expect(source.slice(size.start, size.end)).toBe('font-size: 12px !important')
    expect(size.important).toBe(true)
    expect(size.fontShorthand).toBe('inherit')
    expect(size.line).toBe(3)
  })
})

function indexOf(file: string, source: string): SourceIndex {
  return {
    hashToFile: buildHashIndex([file]),
    byFile: new Map([[file, indexSourceDeclarations(file, source)]]),
    globals: [],
    unparsed: [],
  }
}

describe('mapPart', () => {
  const file = 'src/lib/test_component.svelte'
  const source =
    '<p class="a"></p>\n<style>\n    .a { color: red; }\n    .a:hover, .a:focus { color: blue; }\n</style>\n'
  const hash = svelteHashFor(file)

  it('maps a scoped live selector to its source declaration through the component hash', () => {
    const mapping = mapPart(indexOf(file, source), `.a.${hash}`, 'color', [], 'red')
    expect(mapping.status).toBe('mapped')
    expect(mapping.decl?.line).toBe(3)
  })

  it("maps a minifier's :is() fold back to the one source rule", () => {
    const mapping = mapPart(indexOf(file, source), `:is(.a.${hash}:hover,.a.${hash}:focus)`, 'color', [], 'blue')
    expect(mapping.decl?.line).toBe(4)
  })

  it('says unmapped for a hash no component has', () => {
    expect(mapPart(indexOf(file, source), '.a.svelte-zzzzzz', 'color', [], 'red').status).toBe('unmapped')
  })
})

describe('RedundancyLedger', () => {
  const file = 'src/lib/test_component.svelte'
  const source = '<p class="a b"></p>\n<style>\n    .a, .b { color: red; }\n    .c { color: red; }\n</style>\n'
  const hash = svelteHashFor(file)
  const index = indexOf(file, source)

  function probe(over: Partial<DeclarationProbe>): DeclarationProbe {
    return {
      id: `|.a.${hash}, .b.${hash}|color|red`,
      sheet: 'x.css',
      media: '',
      selectorText: `.a.${hash}, .b.${hash}`,
      property: 'color',
      value: 'red',
      priority: '',
      partsMatched: [true, false],
      tested: true,
      changed: false,
      ...over,
    }
  }

  it('calls a declaration redundant only once EVERY selector in its list matched somewhere', () => {
    const ledger = new RedundancyLedger()
    ledger.add('one', [probe({})])
    expect(ledger.report(index).redundant).toHaveLength(0)
    ledger.add('two', [probe({ partsMatched: [false, true] })])
    expect(ledger.report(index).redundant.map((r) => r.line)).toEqual([3])
  })

  it('keeps a declaration that changed something on any surface', () => {
    const ledger = new RedundancyLedger()
    ledger.add('one', [probe({ partsMatched: [true, true] })])
    ledger.add('two', [probe({ partsMatched: [true, true], changed: true, changeSample: 'p.a color' })])
    expect(ledger.report(index).redundant).toHaveLength(0)
    expect(ledger.changedIds()).toHaveLength(1)
  })

  it('folds an earlier sweep in through its snapshot', () => {
    const first = new RedundancyLedger()
    first.add('dark', [probe({ partsMatched: [true, true], changed: true })])
    const second = new RedundancyLedger()
    second.load(first.snapshot(), 'prior')
    second.add('light', [probe({ partsMatched: [true, true] })])
    expect(second.report(index).redundant).toHaveLength(0)
  })
})

describe('stateVariantOf', () => {
  it('spots a refined or ancestor-scoped state of the same element setting the same property', () => {
    const file = 'src/lib/test_component.svelte'
    const decls = indexSourceDeclarations(
      file,
      '<p class="tab"></p>\n<style>\n    .tab { color: grey; }\n    .tab.active { color: white; }\n    .other { color: red; }\n</style>\n',
    )
    expect(stateVariantOf(decls[0], decls)).toBe('.tab.active')
    expect(stateVariantOf(decls[2], decls)).toBeNull()
  })
})
