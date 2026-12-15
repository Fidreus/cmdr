/**
 * The byte search's hex field reads like the Hex view: upper case, one space between byte pairs
 * (`50 4B 03 04`), whatever was typed or pasted (`504b0304`, `50 4b 0304`). Whitespace the person
 * types is dropped and the field's own separators are put back, so the query the backend gets is
 * always the canonical spelling. A character that isn't a hex digit is kept (upper-cased), so the
 * bar can still name it (`viewer.search.problem.notHexDigit`).
 */

/** `value` in the Hex view's spelling, and where `caret` lands in it: after the same character. */
export function formatHexQuery(value: string, caret: number): { text: string; caret: number } {
  const kept = (part: string) => part.replace(/\s/g, '').toUpperCase()
  const chars = kept(value)
  const before = kept(value.slice(0, caret)).length
  const text = (chars.match(/.{1,2}/g) ?? []).join(' ')
  // The k-th character (0-based) sits at k + floor(k / 2); the caret goes right after the last one
  // it followed, so after a whole pair it waits before the space, where the next digit goes.
  const at = before === 0 ? 0 : before - 1 + Math.floor((before - 1) / 2) + 1
  return { text, caret: at }
}

/**
 * Formats the hex field as the person types: every `input` rewrites the value with
 * [`formatHexQuery`], keeps the caret after the same digit, and hands the owner the formatted
 * query (`onQuery`). Backspace right after a separator, or Delete right before one, deletes the
 * digit beyond it, or the field would put the space straight back and the key would seem dead.
 * Skips IME composition. Returns the detach.
 */
export function attachHexQueryFormatting(input: HTMLInputElement, onQuery: (text: string) => void): () => void {
  function onBeforeInput(event: InputEvent) {
    const start = input.selectionStart
    if (start === null || start !== input.selectionEnd) return
    if (event.inputType === 'deleteContentBackward' && input.value[start - 1] === ' ') {
      input.setSelectionRange(start - 1, start - 1)
    } else if (event.inputType === 'deleteContentForward' && input.value[start] === ' ') {
      input.setSelectionRange(start + 1, start + 1)
    }
  }

  function onInput(event: Event) {
    if ((event as InputEvent).isComposing) return
    const formatted = formatHexQuery(input.value, input.selectionStart ?? input.value.length)
    if (formatted.text !== input.value) {
      input.value = formatted.text
      input.setSelectionRange(formatted.caret, formatted.caret)
    }
    onQuery(formatted.text)
  }

  input.addEventListener('beforeinput', onBeforeInput)
  input.addEventListener('input', onInput)
  return () => {
    input.removeEventListener('beforeinput', onBeforeInput)
    input.removeEventListener('input', onInput)
  }
}
