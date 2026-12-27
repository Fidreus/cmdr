import { marked } from 'marked'
import { serializeMarkdownFile } from './serialize.mjs'
import { attachMarkdownShortcuts } from './markdown-shortcuts.ts'
import { renderPostBody } from './preview.ts'
import {
  altTextFromFilename,
  arrayBufferToBase64,
  element,
  errorMessage,
  fetchJson,
  formatLongDate,
  formatTime,
  slugify,
  stableHash,
  todayString,
} from './utils.ts'

type EntryKind = 'draft' | 'post'

interface BlogEntry {
  id: string
  kind?: EntryKind
  slug: string
  title: string
  date: string
  description: string
  excerpt: string
  cover?: string
  body: string
  path?: string
  updatedAt?: string
}

interface EntrySummary {
  kind: EntryKind
  id?: string
  slug: string
  title: string
  date: string
  description: string
  updatedAt: string
  path: string
}

interface EntryListResponse {
  drafts: EntrySummary[]
  posts: EntrySummary[]
}

interface Backup {
  entry: BlogEntry
  writtenAt: number
}

const backupKey = 'cmdr-blog-editor-backup'
const autosaveDelayMs = 750

const entrySelect = element<HTMLSelectElement>('entrySelect')
const saveStatus = element<HTMLElement>('saveStatus')
const newDraftButton = element<HTMLButtonElement>('newDraftButton')
const deleteDraftButton = element<HTMLButtonElement>('deleteDraftButton')
const imageInput = element<HTMLInputElement>('imageInput')
const addImageButton = element<HTMLButtonElement>('addImageButton')
const saveButton = element<HTMLButtonElement>('saveButton')
const publishButton = element<HTMLButtonElement>('publishButton')
const overwriteInput = element<HTMLInputElement>('overwriteInput')
const backupBanner = element<HTMLElement>('backupBanner')
const restoreBackupButton = element<HTMLButtonElement>('restoreBackupButton')
const titleInput = element<HTMLInputElement>('titleInput')
const slugInput = element<HTMLInputElement>('slugInput')
const dateInput = element<HTMLInputElement>('dateInput')
const copyMarkdownButton = element<HTMLButtonElement>('copyMarkdownButton')
const descriptionInput = element<HTMLTextAreaElement>('descriptionInput')
const excerptInput = element<HTMLTextAreaElement>('excerptInput')
const bodyInput = element<HTMLTextAreaElement>('bodyInput')
const previewDate = element<HTMLTimeElement>('previewDate')
const previewTitle = element<HTMLElement>('previewTitle')
const previewDescription = element<HTMLElement>('previewDescription')
const previewExcerpt = element<HTMLElement>('previewExcerpt')
const previewExcerptBody = element<HTMLElement>('previewExcerptBody')
const previewBody = element<HTMLElement>('previewBody')
const formattingHelpButton = element<HTMLButtonElement>('formattingHelpButton')
const formattingHelp = element<HTMLDialogElement>('formattingHelp')
const formattingHelpClose = element<HTMLButtonElement>('formattingHelpClose')

let entry: BlogEntry = emptyEntry()
let slugEditedByHand = false
let saveTimer: number | undefined
let saveInFlight = false
let saveAgain = false
let lastDiskHash = ''
let latestKnownDiskTime = 0
let previewRevision = 0

marked.use({
  gfm: true,
  breaks: false,
})

void initialize()

async function initialize() {
  attachListeners()
  setStatus('Loading drafts...')
  await refreshEntryList()
  applyEntry(emptyEntry(), { markSaved: true })
  checkBackup()
  setStatus('Ready. Drafts autosave to .blog-drafts/.')
}

function attachListeners() {
  entrySelect.addEventListener('change', () => {
    void loadSelectedEntry()
  })

  newDraftButton.addEventListener('click', () => {
    applyEntry(emptyEntry(), { markSaved: true, checkBackup: true })
    entrySelect.value = ''
    setStatus('New draft. Autosave starts after you add a title.')
  })

  deleteDraftButton.addEventListener('click', () => {
    void deleteCurrentDraft()
  })

  addImageButton.addEventListener('click', () => {
    imageInput.click()
  })

  imageInput.addEventListener('change', () => {
    const files = Array.from(imageInput.files ?? [])
    imageInput.value = ''
    void uploadAndInsertImages(files)
  })

  saveButton.addEventListener('click', () => {
    void saveNow()
  })

  publishButton.addEventListener('click', () => {
    void publish()
  })

  restoreBackupButton.addEventListener('click', () => {
    const backup = readBackup()
    if (!backup) {
      return
    }
    applyEntry(backup.entry, { markSaved: false })
    markChanged({ immediate: true })
    backupBanner.hidden = true
    setStatus('Restored browser backup. Saving to disk...')
  })

  titleInput.addEventListener('input', () => {
    entry.title = titleInput.value
    if (!slugEditedByHand) {
      entry.slug = slugify(entry.title)
      slugInput.value = entry.slug
    }
    markChanged()
  })

  slugInput.addEventListener('input', () => {
    slugEditedByHand = true
    entry.slug = slugify(slugInput.value)
    slugInput.value = entry.slug
    markChanged()
  })

  dateInput.addEventListener('input', () => {
    entry.date = dateInput.value
    markChanged()
  })

  descriptionInput.addEventListener('input', () => {
    entry.description = descriptionInput.value
    markChanged()
  })

  excerptInput.addEventListener('input', () => {
    entry.excerpt = excerptInput.value
    markChanged()
  })

  copyMarkdownButton.addEventListener('click', () => {
    void copyMarkdown()
  })

  bodyInput.addEventListener('input', () => {
    entry.body = bodyInput.value
    markChanged()
  })

  for (const field of [bodyInput, descriptionInput, excerptInput]) {
    attachMarkdownShortcuts(field)
  }

  formattingHelpButton.addEventListener('click', () => {
    formattingHelp.showModal()
  })

  formattingHelpClose.addEventListener('click', () => {
    formattingHelp.close()
  })

  formattingHelp.addEventListener('click', (event) => {
    if (event.target === formattingHelp) {
      formattingHelp.close()
    }
  })

  bodyInput.addEventListener('paste', (event) => {
    const files = Array.from(event.clipboardData?.files ?? []).filter((file) => file.type.startsWith('image/'))
    if (files.length === 0) {
      return
    }

    event.preventDefault()
    void uploadAndInsertImages(files)
  })

  bodyInput.addEventListener('dragover', (event) => {
    if (event.dataTransfer?.types.includes('Files')) {
      event.preventDefault()
      bodyInput.classList.add('is-dragging')
    }
  })

  bodyInput.addEventListener('dragleave', () => {
    bodyInput.classList.remove('is-dragging')
  })

  bodyInput.addEventListener('drop', (event) => {
    const files = Array.from(event.dataTransfer?.files ?? []).filter((file) => file.type.startsWith('image/'))
    if (files.length === 0) {
      return
    }

    event.preventDefault()
    bodyInput.classList.remove('is-dragging')
    void uploadAndInsertImages(files)
  })

  window.addEventListener('keydown', (event) => {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 's') {
      event.preventDefault()
      void saveNow()
    }
  })

  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'hidden') {
      writeBackup()
      flushSaveOnExit()
    }
  })

  window.addEventListener('pagehide', () => {
    writeBackup()
    flushSaveOnExit()
  })

  window.addEventListener('beforeunload', (event) => {
    writeBackup()
    if (canSaveToDisk() && currentHash() !== lastDiskHash) {
      event.preventDefault()
    }
  })
}

async function refreshEntryList() {
  const response = await fetchJson<EntryListResponse>('/dev/blog/api/drafts')
  entrySelect.replaceChildren()

  const placeholder = document.createElement('option')
  placeholder.value = ''
  placeholder.textContent = 'New draft'
  entrySelect.append(placeholder)

  appendGroup('Drafts', response.drafts)
  appendGroup('Published posts', response.posts)
}

function appendGroup(label: string, entries: EntrySummary[]) {
  if (entries.length === 0) {
    return
  }

  const group = document.createElement('optgroup')
  group.label = label
  for (const item of entries) {
    const option = document.createElement('option')
    option.value = `${item.kind}:${item.kind === 'draft' ? (item.id ?? item.slug) : item.slug}`
    option.textContent = `${item.title || item.slug} (${item.slug})`
    group.append(option)
  }
  entrySelect.append(group)
}

async function loadSelectedEntry() {
  if (!entrySelect.value) {
    applyEntry(emptyEntry(), { markSaved: true, checkBackup: true })
    return
  }

  const [kind, entryId] = entrySelect.value.split(':') as [EntryKind, string]
  setStatus(`Loading ${entryId}...`)
  const loaded = await fetchJson<BlogEntry>(`/dev/blog/api/${kind === 'draft' ? 'drafts' : 'posts'}/${entryId}`)
  loaded.kind = kind
  applyEntry(loaded, { markSaved: true, checkBackup: true })
  setStatus(
    kind === 'draft'
      ? `Loaded draft ${loaded.slug}.`
      : `Loaded published post ${loaded.slug}. Edits autosave to the live post.`,
  )
}

function applyEntry(nextEntry: BlogEntry, options: { markSaved: boolean; checkBackup?: boolean }) {
  entry = { ...emptyEntry(), ...nextEntry }
  slugEditedByHand = entry.slug.length > 0
  latestKnownDiskTime = nextEntry.updatedAt ? new Date(nextEntry.updatedAt).getTime() : 0

  titleInput.value = entry.title
  slugInput.value = entry.slug
  dateInput.value = entry.date
  descriptionInput.value = entry.description
  excerptInput.value = entry.excerpt
  bodyInput.value = entry.body

  const hash = currentHash()
  if (options.markSaved) {
    lastDiskHash = hash
  }

  updateModeUi()
  void renderPreview()
  if (options.checkBackup) {
    checkBackup()
  }
}

function markChanged(options: { immediate?: boolean } = {}) {
  writeBackup()
  void renderPreview()
  if (options.immediate) {
    void saveNow()
    return
  }
  scheduleSave()
}

function scheduleSave() {
  window.clearTimeout(saveTimer)
  saveTimer = window.setTimeout(() => {
    void saveNow()
  }, autosaveDelayMs)
}

async function saveNow() {
  window.clearTimeout(saveTimer)

  if (!canSaveToDisk()) {
    setStatus('Add a title and slug before disk autosave can start.', 'warning')
    return
  }

  if (saveInFlight) {
    saveAgain = true
    return
  }

  const snapshot = toPayload()
  const snapshotHash = stableHash(snapshot)
  if (snapshotHash === lastDiskHash) {
    setStatus('Already saved.')
    return
  }

  saveInFlight = true
  setStatus('Saving...')

  // A loaded published post saves straight back to its own file in src/content/blog/; everything else
  // is staged as a draft. The post is the source of truth, so editing it never forks a draft.
  const editingPost = entry.kind === 'post'

  try {
    const response = await fetchJson<{ id?: string; slug: string; path: string; updatedAt: string }>(
      editingPost ? `/dev/blog/api/posts/${snapshot.slug}` : `/dev/blog/api/drafts/${snapshot.id}`,
      {
        method: 'PUT',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(snapshot),
      },
    )

    lastDiskHash = snapshotHash
    latestKnownDiskTime = new Date(response.updatedAt).getTime()
    if (!editingPost) {
      entry.kind = 'draft'
    }
    clearBackupIfCurrent(snapshotHash)
    setStatus(`Saved ${formatTime(new Date())} to ${response.path}.`)
    await refreshEntryList()
    entrySelect.value = editingPost ? `post:${snapshot.slug}` : `draft:${response.id}`
    updateModeUi()
  } catch (error) {
    setStatus(`Save failed: ${errorMessage(error)}`, 'error')
  } finally {
    saveInFlight = false
    if (saveAgain) {
      saveAgain = false
      await saveNow()
    }
  }
}

function flushSaveOnExit() {
  if (!canSaveToDisk()) {
    return
  }

  const payload = toPayload()
  const hash = stableHash(payload)
  if (hash === lastDiskHash) {
    return
  }

  const body = JSON.stringify(payload)
  if (body.length > 60_000) {
    return
  }

  const url = entry.kind === 'post' ? `/dev/blog/api/posts/${payload.slug}` : `/dev/blog/api/drafts/${payload.id}`
  void fetch(url, {
    method: 'PUT',
    headers: { 'content-type': 'application/json' },
    body,
    keepalive: true,
  })
}

async function publish() {
  if (!canSaveToDisk()) {
    setStatus('Add a title and slug before publishing.', 'warning')
    return
  }

  await saveNow()
  const payload = { ...toPayload(), overwrite: overwriteInput.checked }
  setStatus('Publishing...')

  try {
    const response = await fetchJson<{ slug: string; path: string }>(`/dev/blog/api/publish/${payload.id}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(payload),
    })

    // The published post is now the editable source of truth, so retire the draft it came from (this is
    // what stops duplicate draft + post pairs piling up) and switch the editor to the live post, where
    // further edits autosave in place. Draft cleanup is best-effort: a publish that succeeded still counts.
    await fetchJson(`/dev/blog/api/drafts/${payload.id}`, { method: 'DELETE' }).catch(() => {})
    clearBackupForEntry(payload.id)
    await refreshEntryList()
    entrySelect.value = `post:${response.slug}`
    await loadSelectedEntry()
    setStatus(`Published to ${response.path}. Now editing the live post; changes autosave.`)
  } catch (error) {
    setStatus(`Publish failed: ${errorMessage(error)}`, 'error')
  }
}

async function uploadAndInsertImages(files: File[]) {
  if (files.length === 0) {
    return
  }

  setStatus(files.length === 1 ? 'Processing image...' : `Processing ${files.length} images...`)

  try {
    const snippets: string[] = []
    for (const file of files) {
      const uploaded = await uploadImage(file)
      snippets.push(`![${altTextFromFilename(file.name)}](${uploaded.markdownPath})`)
    }

    insertAtCursor(snippets.join('\n\n'))
    markChanged({ immediate: true })
    setStatus(files.length === 1 ? 'Image inserted, saving...' : 'Images inserted, saving...')
  } catch (error) {
    setStatus(`Image upload failed: ${errorMessage(error)}`, 'error')
  }
}

async function uploadImage(file: File) {
  if (!file.type.startsWith('image/')) {
    throw new Error(`${file.name} is not an image.`)
  }

  const dataBase64 = arrayBufferToBase64(await file.arrayBuffer())
  const endpoint =
    entry.kind === 'post' ? `/dev/blog/api/posts/${entry.slug}/assets` : `/dev/blog/api/drafts/${entry.id}/assets`
  return fetchJson<{ filename: string; markdownPath: string; url: string; path: string }>(endpoint, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ name: file.name, mimeType: file.type, dataBase64 }),
  })
}

function insertAtCursor(markdown: string) {
  const start = bodyInput.selectionStart
  const end = bodyInput.selectionEnd
  const before = bodyInput.value.slice(0, start)
  const after = bodyInput.value.slice(end)
  const prefix = before && !before.endsWith('\n\n') ? (before.endsWith('\n') ? '\n' : '\n\n') : ''
  const suffix = after && !after.startsWith('\n\n') ? (after.startsWith('\n') ? '\n' : '\n\n') : ''
  const insertion = `${prefix}${markdown}${suffix}`
  bodyInput.value = `${before}${insertion}${after}`
  const cursor = before.length + insertion.length
  bodyInput.setSelectionRange(cursor, cursor)
  bodyInput.focus()
  entry.body = bodyInput.value
}

async function deleteCurrentDraft() {
  if (entry.kind !== 'draft') {
    setStatus('Only saved drafts can be deleted.', 'warning')
    return
  }

  const label = entry.title || entry.slug || entry.id
  if (!window.confirm(`Delete draft "${label}"? This removes its file from .blog-drafts/.`)) {
    return
  }

  window.clearTimeout(saveTimer)
  setStatus('Deleting draft...')

  try {
    await fetchJson<{ ok: true }>(`/dev/blog/api/drafts/${entry.id}`, { method: 'DELETE' })
    clearBackupForEntry(entry.id)
    await refreshEntryList()
    applyEntry(emptyEntry(), { markSaved: true, checkBackup: true })
    entrySelect.value = ''
    setStatus(`Deleted draft ${label}.`)
  } catch (error) {
    setStatus(`Delete failed: ${errorMessage(error)}`, 'error')
  }
}

async function renderPreview() {
  const revision = (previewRevision += 1)
  previewTitle.textContent = entry.title || 'Untitled post'
  previewDate.dateTime = entry.date
  previewDate.textContent = formatLongDate(entry.date)
  previewDescription.textContent = entry.description

  // The excerpt is the markdown blurb shown under the title on /blog (links and all), so render it
  // through marked just like the real index does, instead of leaving it looking like dead plain text.
  const excerptSource = entry.excerpt.trim()
  previewExcerpt.hidden = excerptSource.length === 0
  previewExcerptBody.innerHTML = excerptSource ? await Promise.resolve(marked.parse(excerptSource)) : ''

  const html = await Promise.resolve(marked.parse(entry.body || ''))
  if (revision === previewRevision) {
    renderPostBody(previewBody, html, assetUrlFor)
  }
}

function checkBackup() {
  const backup = readBackup()
  if (!backup || !hasMeaningfulContent(backup.entry)) {
    backupBanner.hidden = true
    return
  }

  const backupHash = stableHash(backup.entry)
  const sameDraft = backup.entry.id === entry.id
  const currentBlank = !hasMeaningfulContent(entry)
  const sameAsCurrent = backupHash === currentHash()
  const alreadyOnDisk = sameDraft && backup.writtenAt <= latestKnownDiskTime
  backupBanner.hidden = sameAsCurrent || alreadyOnDisk || (!sameDraft && !currentBlank)
}

function writeBackup() {
  if (!hasMeaningfulContent(entry)) {
    return
  }

  const backup: Backup = { entry: toPayload(), writtenAt: Date.now() }
  localStorage.setItem(backupKey, JSON.stringify(backup))
}

function readBackup(): Backup | null {
  const raw = localStorage.getItem(backupKey)
  if (!raw) {
    return null
  }

  try {
    const parsed = JSON.parse(raw) as Backup
    if (!parsed.entry || typeof parsed.writtenAt !== 'number') {
      return null
    }
    parsed.entry = { ...emptyEntry(), ...parsed.entry }
    return parsed
  } catch {
    return null
  }
}

function clearBackupIfCurrent(savedHash: string) {
  const backup = readBackup()
  if (backup && backup.entry.id === entry.id && stableHash(backup.entry) === savedHash) {
    localStorage.removeItem(backupKey)
    backupBanner.hidden = true
  }
}

function clearBackupForEntry(entryId: string) {
  const backup = readBackup()
  if (backup?.entry.id === entryId) {
    localStorage.removeItem(backupKey)
    backupBanner.hidden = true
  }
}

function toPayload(): BlogEntry {
  return {
    id: entry.id,
    slug: entry.slug,
    title: entry.title,
    date: entry.date,
    description: entry.description,
    excerpt: entry.excerpt,
    cover: entry.cover ?? '',
    body: entry.body,
  }
}

async function copyMarkdown() {
  // Reuse the dev server's exporter so the clipboard text matches the published file. `includeSlug`
  // keeps the slug in the frontmatter, which is useful context when pasting a draft to an agent.
  const markdown = serializeMarkdownFile(toPayload(), { includeSlug: true })
  try {
    await navigator.clipboard.writeText(markdown)
    setStatus('Copied the post as markdown to your clipboard.')
  } catch (error) {
    setStatus(`Copy failed: ${errorMessage(error)}`, 'error')
  }
}

function canSaveToDisk() {
  return entry.title.trim().length > 0 && entry.slug.trim().length > 0
}

function currentHash() {
  return stableHash(toPayload())
}

function emptyEntry(): BlogEntry {
  return {
    id: createDraftId(),
    slug: '',
    title: '',
    date: todayString(),
    description: '',
    excerpt: '',
    body: '',
  }
}

function hasMeaningfulContent(value: BlogEntry) {
  return Boolean(
    value.title.trim() || value.slug.trim() || value.description.trim() || value.excerpt.trim() || value.body.trim(),
  )
}

function createDraftId() {
  const bytes = new Uint32Array(2)
  crypto.getRandomValues(bytes)
  return `draft-${Date.now().toString(36)}-${Array.from(bytes, (value) => value.toString(36)).join('-')}`
}

function updateModeUi() {
  const isPost = entry.kind === 'post'
  deleteDraftButton.disabled = entry.kind !== 'draft'
  // A published post is its own editable source: its slug is its URL/folder, so lock the slug (renaming
  // is a deliberate manual move, not a silent autosave fork) and hide the publish controls, since edits
  // already autosave to the live file. Publish stays enabled for promoting a draft to a new post.
  slugInput.disabled = isPost
  publishButton.disabled = isPost
  overwriteInput.disabled = isPost
}

function assetUrlFor(filename: string) {
  const encoded = encodeURIComponent(filename)
  // Post images are colocated in the post folder; draft images live under the draft's assets/ subdir.
  return entry.kind === 'post'
    ? `/dev/blog/api/posts/${encodeURIComponent(entry.slug)}/assets/${encoded}`
    : `/dev/blog/api/drafts/${encodeURIComponent(entry.id)}/assets/${encoded}`
}

function setStatus(message: string, tone: 'neutral' | 'warning' | 'error' = 'neutral') {
  saveStatus.textContent = message
  saveStatus.dataset.tone = tone
}
