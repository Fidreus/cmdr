/**
 * The i18n checks on a raw `errors.*` value carrying a `{name, plural, …}` block (`src/lib/intl/raw-plural.ts`):
 * each holds it to the rule it holds a `t()` plural to, read with the raw parser, and leaves the rest of the value raw.
 */
import { describe, expect, it } from 'vitest'
import { rawPluralRenderings, rawTokens, visibleText } from './i18n-catalog-lib.ts'
import { parityDetail } from './i18n-check-parity.ts'
import { platformPluralDetail } from './i18n-check-plural.ts'
import { icuError } from './i18n-check-icu.ts'
import { coverageStatus } from './i18n-check-coverage.ts'
import { pseudoRaw } from './gen-pseudolocale.ts'
import { requirementOf } from './screenshot-text-match.ts'

const KEY = 'errors.write.trashRefused.message.locked'
const EN =
  '{count, plural, one {macOS won’t move {name}, so # item stayed.} other {macOS won’t move {name}, so # items stayed.}}'
const RU =
  '{count, plural, one {macOS не перемещает {name}: # объект остался.} few {macOS не перемещает {name}: # объекта остались.} many {macOS не перемещает {name}: # объектов осталось.} other {macOS не перемещает {name}: # объекта осталось.}}'
const PER_OS = `{platform, select, macos {${EN}} other {Cmdr can’t move {count, plural, one {# item} other {# items}}.}}`

describe('rawTokens', () => {
  it('reads the count’s name and every branch’s tokens, never a branch body as a token', () => {
    expect([...rawTokens(EN)].sort()).toEqual(['count', 'name'])
  })
})

describe('parity', () => {
  it('passes a translation that keeps the block and the tokens', () => {
    expect(parityDetail(KEY, EN, RU)).toBeNull()
  })

  it('fails a bare {count} where the source has a block: the caller passes a number, so it would render literally', () => {
    expect(parityDetail(KEY, EN, 'macOS не перемещает {name}, всего {count}.')).toMatch(
      /plural blocks expected on \{count\}/,
    )
  })

  it('compares the tokens across all branches together, as ICU placeholders are', () => {
    expect(parityDetail(KEY, EN, '{count, plural, one {# объект {name}} other {# объектов}}')).toBeNull()
    expect(parityDetail(KEY, EN, '{count, plural, one {# объект} other {# объектов}}')).toMatch(/token mismatch/)
  })

  it('compares a plural inside a platform branch, branch by branch', () => {
    expect(parityDetail(KEY, PER_OS, PER_OS)).toBeNull()
    const bare = `{platform, select, macos {${EN}} other {Cmdr can’t move {count} items.}}`
    expect(parityDetail(KEY, PER_OS, bare)).toMatch(/other branch: plural blocks expected/)
  })
})

describe('plural coverage', () => {
  it('requires every CLDR category the locale uses', () => {
    expect(platformPluralDetail('ru', EN, RU, KEY)).toBeNull()
    const noFew = '{count, plural, one {# объект {name}} many {# объектов {name}} other {# объекта {name}}}'
    expect(platformPluralDetail('ru', EN, noFew, KEY)).toBe('{count} missing plural category few')
    expect(platformPluralDetail('cs', EN, '{count, plural, one {# {name}} other {# {name}}}', KEY)).toBe(
      '{count} missing plural categories few, many',
    )
  })

  it('counts an exact `=1` beside the categories, never instead of one', () => {
    expect(platformPluralDetail('de', EN, '{count, plural, =1 {Eins {name}} other {# {name}}}', KEY)).toBe(
      '{count} missing plural category one',
    )
  })

  it('needs only `other` where the locale has no plural (Chinese)', () => {
    expect(platformPluralDetail('zh', EN, '{count, plural, other {{name}：# 个项目}}', KEY)).toBeNull()
  })

  it('reads a plural inside a platform branch', () => {
    const ruPerOs = `{platform, select, macos {${RU}} other {Cmdr: {count, plural, one {# объект} other {# объектов}}.}}`
    expect(platformPluralDetail('ru', PER_OS, ruPerOs, KEY)).toBe(
      'other branch: {count} missing plural categories few, many',
    )
  })
})

describe('message syntax', () => {
  it('accepts a canonical raw block with apostrophes and tokens around it', () => {
    expect(icuError(KEY, `Cmdr’s {system_settings} pane isn't open: ${EN}`)).toBeNull()
  })

  it('fails a malformed block', () => {
    expect(icuError(KEY, '{count,plural, one {a} other {b}}')).toMatch(/malformed raw plural/)
    expect(icuError(KEY, '{count, plural, one {a}}')).toMatch(/malformed raw plural/)
    expect(icuError(KEY, '{count, plural, few {a} few {b} other {c}}')).toMatch(/malformed raw plural/)
    expect(icuError(KEY, '{count, selectordinal, one {#st} other {#th}}')).toMatch(/malformed raw plural/)
  })

  it('fails an apostrophe right before a brace inside a block', () => {
    expect(icuError(KEY, "{count, plural, one {the item'} other {the items'}}")).toMatch(/right before a brace/)
  })

  it('fails a plural in a native string, which Rust draws with no plural resolver', () => {
    expect(icuError('menu.edit.undoTrashMany', '{count, plural, one {Undo # item} other {Undo # items}}')).toMatch(
      /native/,
    )
  })
})

describe('coverage', () => {
  it('reads English text under the locale’s own categories as still English', () => {
    const pasted = EN.replace(' other {', ' few {macOS won’t move {name}, so # items stayed.} other {')
    expect(coverageStatus(KEY, EN, { [KEY]: pasted })).toBe('sourceTextOnly')
    expect(coverageStatus(KEY, EN, { [KEY]: RU })).toBeNull()
  })
})

describe('readers that judge words', () => {
  it('render each branch whole, `#` as the count’s insert', () => {
    expect(rawPluralRenderings(EN)).toEqual([
      'macOS won’t move {name}, so {count} item stayed.',
      'macOS won’t move {name}, so {count} items stayed.',
    ])
  })

  it('see a block’s words, never its selectors', () => {
    const words = visibleText(KEY, EN)
    expect(words).toContain('items stayed')
    expect(words).not.toMatch(/plural|other/)
  })

  it('let a screenshot show any one branch', () => {
    expect(requirementOf(KEY, EN).kind).toBe('any')
  })
})

describe('pseudoRaw', () => {
  it('keeps the frame and selectors and transforms each branch body', () => {
    const pseudo = pseudoRaw(EN)
    expect(pseudo.startsWith('{count, plural, one {')).toBe(true)
    expect(pseudo).toContain('} other {')
    expect(pseudo).toContain('{name}')
    expect(pseudo).toContain('#')
    expect(icuError(KEY, pseudo)).toBeNull()
    expect(parityDetail(KEY, EN, pseudo)).toBeNull()
  })
})
