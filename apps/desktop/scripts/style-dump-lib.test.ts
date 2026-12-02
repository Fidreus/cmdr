import { describe, expect, it } from 'vitest'
import type { StyleDumpRow } from '../test/e2e-playwright/style-dump-probe.ts'
import { indexSourceDeclarations } from '../test/e2e-playwright/style-dump-source.ts'
import { defaultSizeHits, deleteDeclarations, diffDumps, type DeletionTarget } from './style-dump-lib.ts'

function row(overrides: Partial<StyleDumpRow>): StyleDumpRow {
  return {
    surface: 'compress',
    window: 'main',
    key: 'div:nth-of-type(1) > span:nth-of-type(1)|Options',
    component: 'src/lib/test_component.svelte',
    path: 'div:nth-of-type(1) > span:nth-of-type(1)',
    text: 'Options',
    classes: ['label', 'svelte-abc'],
    svelteHash: 'svelte-abc',
    svelteHashVia: 'self',
    fontSize: '14px',
    fontWeight: '400',
    color: 'rgb(1, 2, 3)',
    lineHeight: 'normal',
    isTitle: false,
    authorFontSize: true,
    ...overrides,
  }
}

describe('diffDumps', () => {
  it('lists each moved property, old to new, under the component', () => {
    const diff = diffDumps([row({ fontSize: '16px' })], [row({ fontSize: '14px', fontWeight: '500' })])
    const changes = diff.changed.get('src/lib/test_component.svelte')
    expect(changes).toHaveLength(1)
    expect(changes?.[0].changes).toEqual(['fontSize: 16px → 14px', 'fontWeight: 400 → 500'])
    expect(changes?.[0].element).toBe('span.label "Options"')
  })

  it('folds the same change on many surfaces into one entry', () => {
    const before = [row({ surface: 'a', color: 'red' }), row({ surface: 'b', color: 'red' })]
    const after = [row({ surface: 'a', color: 'blue' }), row({ surface: 'b', color: 'blue' })]
    const changes = diffDumps(before, after).changed.get('src/lib/test_component.svelte')
    expect(changes?.map((c) => c.surfaces)).toEqual([['a@main', 'b@main']])
  })

  it('matches across launches despite fresh UUIDs, timestamps, and window labels', () => {
    const path = (id: string): string => `div:nth-of-type(2)[data-listing-id="${id}"] > span:nth-of-type(1)`
    const before = row({
      window: 'viewer-1796246902957',
      path: path('2182a9bc-4aab-47f1-a5a8-ccab91bf4c21'),
      text: 'cmdr-e2e-1796246876179',
    })
    const after = row({
      window: 'viewer-1796247148999',
      path: path('9f3c0b1e-0000-4000-8000-123456789abc'),
      text: 'cmdr-e2e-1796247148941',
      color: 'blue',
    })
    const diff = diffDumps([before], [after])
    expect(diff.matched).toBe(1)
    expect(diff.onlyInOld).toHaveLength(0)
  })

  it('reports elements present on one side only, and nothing for identical dumps', () => {
    const same = diffDumps([row({})], [row({})])
    expect(same.changed.size).toBe(0)
    const moved = diffDumps([row({})], [row({ path: 'div:nth-of-type(2) > span:nth-of-type(1)' })])
    expect(moved.onlyInOld).toHaveLength(1)
    expect(moved.onlyInNew).toHaveLength(1)
  })
})

describe('defaultSizeHits', () => {
  it('flags non-title 16px text and says when no author rule sized it', () => {
    const hits = defaultSizeHits([
      row({ fontSize: '16px', authorFontSize: false }),
      row({ fontSize: '16px', isTitle: true, key: 'h2|Compress' }),
      row({ fontSize: '14px', key: 'p|Body' }),
    ])
    expect(hits).toHaveLength(1)
    expect(hits[0].inherited).toBe(true)
  })
})

describe('deleteDeclarations', () => {
  const svelte = [
    '<p class="a b"></p>',
    '<style>',
    '    .a {',
    '        color: var(--color-text-primary);',
    '        margin: 0;',
    '    }',
    '',
    '    .b {',
    '        font-size: var(--font-size-md);',
    '    }',
    '</style>',
    '',
  ].join('\n')

  function targetsFor(source: string, file: string, picks: { selector: string; property: string }[]): DeletionTarget[] {
    const decls = indexSourceDeclarations(file, source)
    return picks.map((pick) => {
      const decl = decls.find((d) => d.selector === pick.selector && d.property === pick.property)
      if (!decl) throw new Error(`no ${pick.selector} { ${pick.property} }`)
      return decl
    })
  }

  it('deletes one declaration with its line, and an emptied rule whole', () => {
    const file = 'src/lib/test_component.svelte'
    const targets = targetsFor(svelte, file, [
      { selector: '.a', property: 'color' },
      { selector: '.b', property: 'font-size' },
    ])
    const result = deleteDeclarations(file, svelte, targets)
    expect(result.removed).toBe(2)
    expect(result.emptiedRules).toHaveLength(1)
    expect(result.output).toBe(
      ['<p class="a b"></p>', '<style>', '    .a {', '        margin: 0;', '    }', '', '</style>', ''].join('\n'),
    )
  })

  it('drops a <style> block the deletions left empty', () => {
    const file = 'src/lib/test_component.svelte'
    const source = '<p class="a"></p>\n\n<style>\n    .a {\n        color: red;\n    }\n</style>\n'
    const targets = targetsFor(source, file, [{ selector: '.a', property: 'color' }])
    expect(deleteDeclarations(file, source, targets).output).toBe('<p class="a"></p>\n')
  })

  it('takes one of the two blank lines around a rule it removes whole', () => {
    const file = 'src/test-sheet.css'
    const css = '.a { color: red; }\n\n.b { color: red; }\n\n.c { color: red; }\n'
    const targets = targetsFor(css, file, [{ selector: '.b', property: 'color' }])
    expect(deleteDeclarations(file, css, targets).output).toBe('.a { color: red; }\n\n.c { color: red; }\n')
  })

  it('refuses a target whose offset no longer holds that declaration', () => {
    const file = 'src/lib/test_component.svelte'
    const [target] = targetsFor(svelte, file, [{ selector: '.a', property: 'color' }])
    const result = deleteDeclarations(file, `\n${svelte}`, [target])
    expect(result.removed).toBe(0)
    expect(result.missing).toHaveLength(1)
  })

  it('edits a plain .css file at its own offsets, last declaration with no semicolon included', () => {
    const file = 'src/test-sheet.css'
    const css = '.x { color: red; font-weight: 600 }\n'
    const targets = targetsFor(css, file, [{ selector: '.x', property: 'font-weight' }])
    expect(deleteDeclarations(file, css, targets).output).toBe('.x { color: red; }\n')
  })
})
