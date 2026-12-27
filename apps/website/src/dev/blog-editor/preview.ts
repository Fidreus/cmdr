import { INLINE_ICONS, inlineIconMatcher } from '../../plugins/blog-icons.ts'

/**
 * The live preview's post body. It does in the browser what `src/plugins/blog-media.ts` (the rehype
 * plugin) and `BlogCompareSlider.astro` do in the Astro build. Keep the three in sync.
 */
export function renderPostBody(target: HTMLElement, html: string, assetUrlFor: (filename: string) => string) {
  const container = document.createElement('div')
  container.innerHTML = html
  rewritePreviewImageSources(container, assetUrlFor)
  expandBlogMedia(container)
  expandInlineIcons(container)
  target.innerHTML = container.innerHTML
  activateCompareSliders(target)
}

/** Mirror of blog-media.ts `expandInlineIcons`: replace `:name:` tokens with colored icon spans. */
function expandInlineIcons(container: HTMLElement) {
  const walker = document.createTreeWalker(container, NodeFilter.SHOW_TEXT)
  const texts: Text[] = []
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const textNode = node as Text
    if (textNode.parentElement?.closest('code, pre')) continue
    if (textNode.data.includes(':')) texts.push(textNode)
  }
  for (const textNode of texts) {
    const matcher = inlineIconMatcher()
    const fragment = document.createDocumentFragment()
    let last = 0
    let matched = false
    let match: RegExpExecArray | null
    while ((match = matcher.exec(textNode.data))) {
      matched = true
      if (match.index > last) fragment.append(textNode.data.slice(last, match.index))
      const holder = document.createElement('div')
      holder.innerHTML = iconSvgHtml(match[1], match[2])
      fragment.append(holder.firstChild as Node)
      last = match.index + match[0].length
    }
    if (!matched) continue
    if (last < textNode.data.length) fragment.append(textNode.data.slice(last))
    textNode.replaceWith(fragment)
  }
}

function iconSvgHtml(name: string, tooltip?: string): string {
  const paths = INLINE_ICONS[name].paths.map((d) => `<path d="${d}"></path>`).join('')
  const escaped = tooltip?.replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('<', '&lt;')
  const tooltipAttrs = escaped ? ` title="${escaped}" aria-label="${escaped}" role="img" tabindex="0"` : ''
  return `<span class="md-icon md-icon--${name}"${tooltipAttrs}><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths}</svg></span>`
}

function rewritePreviewImageSources(container: HTMLElement, assetUrlFor: (filename: string) => string) {
  for (const image of Array.from(container.querySelectorAll('img'))) {
    const source = image.getAttribute('src') ?? ''
    if (/^\.\/[a-z0-9][a-z0-9.-]*\.webp$/.test(source)) {
      image.src = assetUrlFor(source.slice(2))
    }
  }
}

/**
 * Mirrors src/plugins/blog-media.ts for the preview (the real rehype plugin only runs in the Astro
 * build): expand `{theme}` images into a light/dark pair, then turn a paragraph of 2+ images into a
 * captioned comparison row. Keep in sync with the plugin.
 */
function expandBlogMedia(container: HTMLElement) {
  for (const image of Array.from(container.querySelectorAll('img'))) {
    // marked may percent-encode the `{` `}`, so accept both `{theme}` and `%7Btheme%7D` (see blog-media.ts).
    const source = (image.getAttribute('src') ?? '').replace(/%7b/gi, '{').replace(/%7d/gi, '}')
    if (!source.includes('{theme}')) {
      continue
    }
    const span = document.createElement('span')
    span.className = 'theme-image'
    for (const theme of ['light', 'dark'] as const) {
      const variant = document.createElement('img')
      variant.src = source.replaceAll('{theme}', theme)
      variant.alt = image.getAttribute('alt') ?? ''
      const title = image.getAttribute('title')
      if (title) {
        variant.title = title
      }
      variant.className = `theme-image__${theme}`
      span.append(variant)
    }
    image.replaceWith(span)
  }

  for (const table of Array.from(container.querySelectorAll('table'))) {
    const scroll = document.createElement('div')
    scroll.className = 'table-scroll'
    table.replaceWith(scroll)
    scroll.append(table)
  }

  for (const paragraph of Array.from(container.querySelectorAll('p'))) {
    const meaningful = Array.from(paragraph.childNodes).filter(isMeaningfulNode)
    const images = meaningful.filter(isImageCell)
    if (images.length < 2) {
      continue
    }
    const token = meaningful
      .filter((node) => node.nodeType === Node.TEXT_NODE)
      .map((node) => (node.textContent ?? '').trim())
      .join('')
    if (images.length === 2 && token === '[slider]') {
      paragraph.replaceWith(buildSlider(images[0], images[1]))
      continue
    }
    if (images.length !== meaningful.length) {
      continue
    }
    paragraph.classList.add('blog-figure-row')
    paragraph.replaceChildren(...images.map(figureCell))
  }
}

function figureCell(cell: HTMLElement): HTMLElement {
  const figure = document.createElement('span')
  figure.className = 'blog-figure'
  figure.append(cell)
  const caption = captionFor(cell)
  if (caption) {
    const captionEl = document.createElement('span')
    captionEl.className = 'blog-figure__cap'
    captionEl.textContent = caption
    figure.append(captionEl)
  }
  return figure
}

/** Build a comparison slider (mirrors `buildSlider` in src/plugins/blog-media.ts). */
function buildSlider(before: HTMLElement, after: HTMLElement): HTMLElement {
  const beforeCap = captionFor(before)
  const afterCap = captionFor(after)
  const pane = (cell: HTMLElement, role: 'base' | 'top', caption: string, side: 'before' | 'after') => {
    const span = document.createElement('span')
    span.className = `img-compare__pane img-compare__${role}`
    span.append(cell)
    if (caption) {
      const label = document.createElement('span')
      label.className = `img-compare__label img-compare__label--${side}`
      label.textContent = caption
      span.append(label)
    }
    return span
  }

  const root = document.createElement('div')
  root.className = 'img-compare'
  root.dataset.imgCompare = ''
  root.setAttribute('style', '--reveal: 50; --slant: 9;')

  const divider = document.createElement('span')
  divider.className = 'img-compare__divider'
  divider.setAttribute('aria-hidden', 'true')

  const both = beforeCap && afterCap ? `${beforeCap} and ${afterCap}` : 'the two images'

  const range = document.createElement('input')
  range.type = 'range'
  range.min = '0'
  range.max = '100'
  range.value = '50'
  range.className = 'img-compare__range'
  range.setAttribute('aria-label', `Drag to compare ${both}`)

  const expand = document.createElement('button')
  expand.type = 'button'
  expand.className = 'img-compare__expand'
  expand.dataset.imgCompareExpand = ''
  expand.setAttribute('aria-haspopup', 'dialog')
  expand.setAttribute('aria-label', `View ${both} full size`)
  expand.innerHTML =
    '<svg class="img-compare__expand-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="15 3 21 3 21 9"></polyline><polyline points="9 21 3 21 3 15"></polyline><line x1="21" y1="3" x2="14" y2="10"></line><line x1="3" y1="21" x2="10" y2="14"></line></svg>'

  const lightbox = document.createElement('dialog')
  lightbox.className = 'img-compare__lightbox'
  lightbox.dataset.imgCompareLightbox = ''
  lightbox.setAttribute('aria-label', `${both} compared`)
  const lightboxClose = document.createElement('button')
  lightboxClose.type = 'button'
  lightboxClose.className = 'img-compare__lightbox-close'
  lightboxClose.dataset.imgCompareClose = ''
  lightboxClose.setAttribute('aria-label', 'Close')
  lightboxClose.innerHTML =
    '<svg class="img-compare__lightbox-close-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>'
  const grid = document.createElement('div')
  grid.className = 'img-compare__lightbox-grid'
  grid.append(lightboxFigure(before, false), lightboxFigure(after, true))
  lightbox.append(lightboxClose, grid)

  root.append(
    pane(after, 'base', afterCap, 'after'),
    pane(before, 'top', beforeCap, 'before'),
    divider,
    range,
    expand,
    lightbox,
  )
  return root
}

function lightboxFigure(cell: HTMLElement, featured: boolean): HTMLElement {
  const figure = document.createElement('figure')
  figure.className = featured
    ? 'img-compare__lightbox-figure img-compare__lightbox-figure--feature'
    : 'img-compare__lightbox-figure'
  figure.append(cell.cloneNode(true))
  const caption = captionFor(cell)
  if (caption) {
    const figcaption = document.createElement('figcaption')
    figcaption.textContent = caption
    figure.append(figcaption)
  }
  return figure
}

const SLANT_MAX = 18 // half-width % of the wipe at the far right; ~30° at the slider's aspect.

/** Wire the preview's comparison sliders (mirrors BlogCompareSlider.astro). */
function activateCompareSliders(root: HTMLElement) {
  root.querySelectorAll<HTMLElement>('[data-img-compare]').forEach((slider) => {
    const range = slider.querySelector<HTMLInputElement>('.img-compare__range')
    const lightbox = slider.querySelector<HTMLDialogElement>('[data-img-compare-lightbox]')
    const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches
    let dragging = false

    // Mirrors BlogCompareSlider.astro: --reveal is unclamped (the slant needs it slightly outside
    // 0–100 to reach corners); --slant grows with position; the divider rotation is derived so the bar
    // matches the clipped seam.
    const apply = (reveal: number, slant: number, rect: DOMRect) => {
      const angle = (Math.atan(((2 * slant) / 100) * (rect.width / rect.height)) * 180) / Math.PI
      slider.style.setProperty('--reveal', String(reveal))
      slider.style.setProperty('--slant', String(slant))
      slider.style.setProperty('--divider-rot', `${angle}deg`)
      if (range) {
        const value = String(Math.max(0, Math.min(100, Math.round(reveal))))
        if (range.value !== value) {
          range.value = value
        }
      }
    }
    const revealFromPointer = (clientX: number, clientY: number) => {
      const rect = slider.getBoundingClientRect()
      if (rect.width <= 0 || rect.height <= 0) {
        return
      }
      const cx = Math.max(0, Math.min(100, ((clientX - rect.left) / rect.width) * 100))
      const cy = Math.max(0, Math.min(1, (clientY - rect.top) / rect.height))
      const slant = (SLANT_MAX * cx) / 100
      apply(cx + slant * (2 * cy - 1), slant, rect)
    }

    slider.addEventListener('pointerdown', (event) => {
      if (lightbox?.open) {
        return
      }
      if ((event.target as HTMLElement).closest('.img-compare__expand, .img-compare__lightbox')) {
        return
      }
      dragging = true
      slider.setPointerCapture?.(event.pointerId)
      revealFromPointer(event.clientX, event.clientY)
    })
    const endDrag = () => {
      dragging = false
    }
    slider.addEventListener('pointerup', endDrag)
    slider.addEventListener('pointercancel', endDrag)
    slider.addEventListener('pointermove', (event) => {
      if (lightbox?.open) {
        return
      }
      if (!reduceMotion || dragging) {
        revealFromPointer(event.clientX, event.clientY)
      }
    })
    range?.addEventListener('input', () => {
      const rect = slider.getBoundingClientRect()
      const reveal = Number(range.value)
      apply(reveal, (SLANT_MAX * reveal) / 100, rect)
    })

    const expand = slider.querySelector<HTMLButtonElement>('[data-img-compare-expand]')
    const close = slider.querySelector<HTMLButtonElement>('[data-img-compare-close]')
    expand?.addEventListener('click', () => lightbox?.showModal())
    close?.addEventListener('click', () => lightbox?.close())
    lightbox?.addEventListener('click', (event) => {
      if (event.target === lightbox) {
        lightbox.close()
      }
    })
  })
}

function isMeaningfulNode(node: ChildNode): boolean {
  return node.nodeType !== Node.TEXT_NODE || (node.textContent ?? '').trim().length > 0
}

function isImageCell(node: ChildNode): node is HTMLElement {
  if (!(node instanceof HTMLElement)) {
    return false
  }
  return node.tagName === 'IMG' || (node.tagName === 'SPAN' && node.classList.contains('theme-image'))
}

function captionFor(cell: HTMLElement): string {
  const image = cell.tagName === 'IMG' ? cell : cell.querySelector('img')
  return image?.getAttribute('title') ?? ''
}
