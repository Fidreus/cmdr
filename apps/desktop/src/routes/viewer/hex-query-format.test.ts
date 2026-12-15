import { describe, it, expect } from 'vitest'
import { formatHexQuery, attachHexQueryFormatting } from './hex-query-format'

describe('formatHexQuery — the hex field reads like the Hex view', () => {
  it('upper-cases and groups into byte pairs, whatever was typed', () => {
    expect(formatHexQuery('504b0304', 8).text).toBe('50 4B 03 04')
    expect(formatHexQuery('50 4b 03 04', 11).text).toBe('50 4B 03 04')
    expect(formatHexQuery(' 5  04b0 304 ', 13).text).toBe('50 4B 03 04')
    expect(formatHexQuery('', 0)).toEqual({ text: '', caret: 0 })
  })

  it('keeps an odd last digit on its own, for the next one to join', () => {
    expect(formatHexQuery('504', 3)).toEqual({ text: '50 4', caret: 4 })
  })

  it('keeps a non-hex character, so the bar can say which one is wrong', () => {
    expect(formatHexQuery('50zz', 4).text).toBe('50 ZZ')
  })

  it('keeps the caret after the same digit it followed', () => {
    // Typing the third digit at the end: after it, past the new space.
    expect(formatHexQuery('50C', 3).caret).toBe(4)
    // Typing in the middle: `50 4B` with `A` typed after the 5 reads `5A04B`.
    expect(formatHexQuery('5A0 4B', 2)).toEqual({ text: '5A 04 B', caret: 2 })
    // After a whole pair the caret sits before the space, where the next digit goes.
    expect(formatHexQuery('504B', 2).caret).toBe(2)
    expect(formatHexQuery('504B', 0).caret).toBe(0)
  })
})

describe('attachHexQueryFormatting — the field as you type', () => {
  function field(value: string, caret: number) {
    const input = document.createElement('input')
    document.body.append(input)
    input.value = value
    input.setSelectionRange(caret, caret)
    const seen: string[] = []
    const detach = attachHexQueryFormatting(input, (text) => seen.push(text))
    return { input, seen, detach }
  }

  function type(input: HTMLInputElement, value: string, caret: number) {
    input.value = value
    input.setSelectionRange(caret, caret)
    input.dispatchEvent(new InputEvent('input', { inputType: 'insertText' }))
  }

  it('formats what was typed and hands the owner the formatted query', () => {
    const { input, seen } = field('', 0)
    type(input, 'ab', 2)
    type(input, 'AB1', 3)
    expect(input.value).toBe('AB 1')
    expect(input.selectionStart).toBe(4)
    expect(seen.at(-1)).toBe('AB 1')
  })

  it('Backspace right after a separator deletes the digit before it, not just the space', () => {
    const { input } = field('AB CD', 3)
    const backspace = new InputEvent('beforeinput', { inputType: 'deleteContentBackward', cancelable: true })
    input.dispatchEvent(backspace)
    // The caret steps over the space, so the browser's own delete takes the `B`.
    expect(input.selectionStart).toBe(2)
  })

  it('Delete right before a separator deletes the digit after it', () => {
    const { input } = field('AB CD', 2)
    input.dispatchEvent(new InputEvent('beforeinput', { inputType: 'deleteContentForward', cancelable: true }))
    expect(input.selectionStart).toBe(3)
  })

  it('stops formatting once detached (the text query is typed as is)', () => {
    const { input, detach } = field('', 0)
    detach()
    type(input, 'ab', 2)
    expect(input.value).toBe('ab')
  })
})
