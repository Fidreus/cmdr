/** ⌘B, ⌘I, and ⌘K in the editor's textareas. Each edit fires `input`, so autosave sees it. */

export function attachMarkdownShortcuts(textarea: HTMLTextAreaElement) {
  textarea.addEventListener('keydown', (event) => {
    if (!(event.metaKey || event.ctrlKey) || event.altKey) {
      return
    }
    const key = event.key.toLowerCase()
    if (key === 'b') {
      event.preventDefault()
      wrapSelection(textarea, '**', '**')
    } else if (key === 'i') {
      event.preventDefault()
      wrapSelection(textarea, '_', '_')
    } else if (key === 'k') {
      event.preventDefault()
      insertLink(textarea)
    }
  })
}

function wrapSelection(textarea: HTMLTextAreaElement, before: string, after: string) {
  const { selectionStart: start, selectionEnd: end, value } = textarea
  const selected = value.slice(start, end)
  textarea.value = `${value.slice(0, start)}${before}${selected}${after}${value.slice(end)}`
  if (selected) {
    textarea.setSelectionRange(start + before.length, end + before.length)
  } else {
    const caret = start + before.length
    textarea.setSelectionRange(caret, caret)
  }
  textarea.focus()
  textarea.dispatchEvent(new Event('input'))
}

function insertLink(textarea: HTMLTextAreaElement) {
  const { selectionStart: start, selectionEnd: end, value } = textarea
  const selected = value.slice(start, end)
  const linkText = selected || 'text'
  const urlPlaceholder = 'url'
  textarea.value = `${value.slice(0, start)}[${linkText}](${urlPlaceholder})${value.slice(end)}`
  if (selected) {
    // Link text is set from the selection, so highlight the `url` placeholder for the next keystroke.
    const urlStart = start + `[${linkText}](`.length
    textarea.setSelectionRange(urlStart, urlStart + urlPlaceholder.length)
  } else {
    // No selection: highlight the `text` placeholder first.
    textarea.setSelectionRange(start + 1, start + 1 + linkText.length)
  }
  textarea.focus()
  textarea.dispatchEvent(new Event('input'))
}
