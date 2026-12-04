import { describe, expect, it } from 'vitest'
import { formatRawPlurals, hasRawPlural, parseRawPlurals, resolveRawPlurals, type RawPluralLocale } from './raw-plural'

/** A locale's rules and digits, built the way the runtime builds them. */
function localeOf(tag: string): RawPluralLocale {
  const rules = new Intl.PluralRules(tag)
  const digits = new Intl.NumberFormat(tag, { maximumFractionDigits: 0 })
  return { select: (n) => rules.select(n), format: (n) => digits.format(n) }
}

const EN = localeOf('en')

const ITEMS = '{count, plural, one {# item stayed where it was.} other {# items stayed where they were.}}'

describe('parseRawPlurals', () => {
  it('reads a plain value as one text run', () => {
    expect(parseRawPlurals('Nothing to count in {path}.')).toEqual([
      { kind: 'text', text: 'Nothing to count in {path}.' },
    ])
  })

  it('splits a block from the text around it', () => {
    expect(parseRawPlurals(`So ${ITEMS} Done.`)).toEqual([
      { kind: 'text', text: 'So ' },
      {
        kind: 'plural',
        arg: 'count',
        branches: [
          { selector: 'one', body: '# item stayed where it was.' },
          { selector: 'other', body: '# items stayed where they were.' },
        ],
      },
      { kind: 'text', text: ' Done.' },
    ])
  })

  it('answers null for a block with no `other`, an unknown or repeated selector, or a plural nested in a branch', () => {
    expect(parseRawPlurals('{count, plural, one {# item}}')).toBeNull()
    expect(parseRawPlurals('{count, plural, single {# item} other {# items}}')).toBeNull()
    expect(parseRawPlurals('{count, plural, one {a} one {b} other {c}}')).toBeNull()
    expect(parseRawPlurals('{count, plural, other {{n, plural, one {x} other {y}}}}')).toBeNull()
    expect(parseRawPlurals('{count, plural, one {# item} other {# items}')).toBeNull()
  })

  it('round-trips through formatRawPlurals', () => {
    const value = `A {name} line. ${ITEMS} {total, plural, =0 {None.} other {# left.}}`
    const parts = parseRawPlurals(value)
    expect(parts).not.toBeNull()
    expect(formatRawPlurals(parts ?? [])).toBe(value)
  })
})

describe('hasRawPlural', () => {
  it('sees only the canonical opener', () => {
    expect(hasRawPlural(ITEMS)).toBe(true)
    expect(hasRawPlural('{count} in all')).toBe(false)
    expect(hasRawPlural('{count,plural,one {x} other {y}}')).toBe(false)
  })
})

describe('resolveRawPlurals', () => {
  it('picks English one and other, with `#` as the formatted number', () => {
    expect(resolveRawPlurals(ITEMS, { count: 1 }, EN)).toBe('1 item stayed where it was.')
    expect(resolveRawPlurals(ITEMS, { count: 3 }, EN)).toBe('3 items stayed where they were.')
    expect(resolveRawPlurals(ITEMS, { count: 1529 }, EN)).toBe('1,529 items stayed where they were.')
  })

  it('writes `#` in the locale’s digits', () => {
    expect(resolveRawPlurals('{n, plural, other {# Dateien}}', { n: 1529 }, localeOf('de'))).toBe('1.529 Dateien')
  })

  it.each([
    ['cs', 1, 'one'],
    ['cs', 3, 'few'],
    ['cs', 5, 'other'],
    ['ru', 1, 'one'],
    ['ru', 21, 'one'],
    ['ru', 3, 'few'],
    ['ru', 5, 'many'],
    ['ru', 11, 'many'],
    ['uk', 1, 'one'],
    ['uk', 22, 'few'],
    ['uk', 5, 'many'],
  ])('picks the CLDR category %s uses for %i (%s)', (tag, n, category) => {
    const value = '{count, plural, one {one #} few {few #} many {many #} other {other #}}'
    expect(resolveRawPlurals(value, { count: n }, localeOf(tag))).toBe(`${category} ${String(n)}`)
  })

  it('lets an exact branch win over the category', () => {
    const value = '{count, plural, =0 {Nothing.} =1 {Just the one.} one {# one} other {# others}}'
    expect(resolveRawPlurals(value, { count: 0 }, EN)).toBe('Nothing.')
    expect(resolveRawPlurals(value, { count: 1 }, EN)).toBe('Just the one.')
    expect(resolveRawPlurals(value, { count: 2 }, EN)).toBe('2 others')
  })

  it('falls back to `other` for a category the block leaves out', () => {
    expect(resolveRawPlurals('{count, plural, one {# soubor} other {# souborů}}', { count: 3 }, localeOf('cs'))).toBe(
      '3 souborů',
    )
  })

  it('keeps tokens, entities, and apostrophes beside and inside a block raw', () => {
    const value =
      "Cmdr couldn’t reach {volumeName}’s trash in {system_settings} &amp; {count, plural, one {Cmdr’s # item isn't there.} other {Cmdr’s # items aren't there.}}"
    expect(resolveRawPlurals(value, { count: 2 }, EN)).toBe(
      "Cmdr couldn’t reach {volumeName}’s trash in {system_settings} &amp; Cmdr’s 2 items aren't there.",
    )
  })

  it('resolves each block by its own count', () => {
    const value =
      '{done, plural, one {# file went} other {# files went}}, {left, plural, one {# stays} other {# stay}}.'
    expect(resolveRawPlurals(value, { done: 1, left: 4 }, EN)).toBe('1 file went, 4 stay.')
  })

  it('reads `other` with `#` untouched when the count is missing, rather than crashing', () => {
    expect(resolveRawPlurals(ITEMS, undefined, EN)).toBe('# items stayed where they were.')
  })

  it('returns a malformed value unchanged', () => {
    const value = '{count, plural, one {# item}}'
    expect(resolveRawPlurals(value, { count: 1 }, EN)).toBe(value)
  })
})
