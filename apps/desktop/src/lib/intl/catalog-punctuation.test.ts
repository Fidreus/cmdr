/* eslint-disable custom/no-isolated-tests -- it reads the catalogs themselves: its subject is their text, which no module changes */
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { expect, it } from 'vitest'

/** A text shortened by hand ("…, then retry." to "….") can keep the comma it no longer needs. */
it('ends no text in a comma and a period', () => {
  const messages = join(import.meta.dirname, 'messages')
  const wrong = readdirSync(messages, { recursive: true, encoding: 'utf8' })
    .filter((file) => file.endsWith('.json'))
    .flatMap((file) => {
      const catalog = JSON.parse(readFileSync(join(messages, file), 'utf8')) as Record<string, unknown>
      return Object.entries(catalog)
        .filter(([, text]) => typeof text === 'string' && /[,;:，；：、]\s*[.。](?=\s|$)/u.test(text))
        .map(([key]) => `${file}: ${key}`)
    })
  expect(wrong).toEqual([])
})
