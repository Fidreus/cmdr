/**
 * The `/themes` reference page's data, shaped for rendering. Everything about a key (its name, group,
 * value kind, house default, range, and doc line) and the built-in themes come from
 * `theme-reference.generated.json`, which `cmdr-theme`'s drift tests generate from the app's one key
 * table (`crates/cmdr-theme/DETAILS.md` § Generated files). This module only adds page wording per
 * group and per value kind, and it throws at build time on a group, kind, or default it has no
 * wording for, so a new key can't silently drop off the page.
 */

import reference from './theme-reference.generated.json'

type GroupId = 'metadata' | 'core' | 'advanced' | 'paneChrome' | 'font'

/** A key's default as the page shows it: nothing, a sentence, a value, or a color per mode. */
export type ThemeKeyDefault =
  | { type: 'none' }
  | { type: 'text'; text: string }
  | { type: 'code'; value: string }
  | { type: 'colors'; light: string; dark: string }

export interface ThemeKeyEntry {
  key: string
  /** What the value looks like, like "Color" or "Whole number". */
  kind: string
  /** The key can't go in `[light]` or `[dark]`. */
  topLevelOnly: boolean
  default: ThemeKeyDefault
  /** Like "9 to 24", for a number with a range. */
  range: string | null
  doc: string
}

export interface ThemeKeyGroup {
  id: GroupId
  /** The heading's id, for links like `/themes#core-colors`. */
  anchor: string
  title: string
  intro: string
  keys: ThemeKeyEntry[]
}

export interface BuiltInTheme {
  id: string
  name: string
  description: string
  /** The theme's TOML file, exactly as the app ships it. */
  source: string
}

const groupWording: Record<GroupId, { anchor: string; title: string; intro: string }> = {
  metadata: {
    anchor: 'about-keys',
    title: 'About the theme',
    intro: 'These describe the theme itself: its name, who made it, and how it treats light and dark mode.',
  },
  core: {
    anchor: 'core-colors',
    title: 'Core colors',
    intro:
      'The colors everything else derives from. Set a few of them and the rest of the app follows: borders, tints, dialogs, and status colors all mix from these.',
  },
  advanced: {
    anchor: 'advanced-colors',
    title: 'Advanced colors',
    intro:
      'Each one overrides a single color that Cmdr otherwise derives from the core colors. Most themes need none of them.',
  },
  paneChrome: {
    anchor: 'pane-chrome',
    title: 'Pane headers and bars',
    intro: 'The column headers, the selection summary under each pane, and the function-key bar.',
  },
  font: {
    anchor: 'fonts',
    title: 'Fonts',
    intro: 'The fonts for the app, the file list, and code. They stay the same in light and dark mode.',
  },
}

const kindWording: Record<string, string> = {
  text: 'Text',
  appearance: '"light", "dark", or "system"',
  builtInId: 'Built-in theme id',
  color: 'Color',
  accentColor: 'Color, or "system"',
  opaqueColor: 'Solid color',
  fontStack: 'Font list',
  integer: 'Whole number',
}

/** Hex colors only, since the page puts them in a `style` attribute for the swatch. */
const hexColor = /^#[0-9a-f]{6}([0-9a-f]{2})?$/

function color(value: unknown, key: string): string {
  if (typeof value !== 'string' || !hexColor.test(value)) {
    throw new Error(`theme reference: "${key}" has a default color the page can't show: ${String(value)}`)
  }
  return value
}

function shapeDefault(raw: unknown, key: string): ThemeKeyDefault {
  if (raw === null) return { type: 'none' }
  const value = raw as Record<string, unknown>
  switch (value.type) {
    case 'colors':
    case 'hue':
      return { type: 'colors', light: color(value.light, key), dark: color(value.dark, key) }
    case 'appColor':
      return { type: 'text', text: 'Your App color setting' }
    case 'unset':
      return { type: 'text', text: 'Not set' }
    case 'platformFont':
      return { type: 'text', text: "The system's font" }
    case 'number':
      return { type: 'code', value: String(value.value) }
    default:
      throw new Error(`theme reference: "${key}" has a default of a type the page doesn't know: ${String(value.type)}`)
  }
}

function isGroupId(group: string): group is GroupId {
  return Object.hasOwn(groupWording, group)
}

function shapeKey(raw: (typeof reference.keys)[number]): ThemeKeyEntry {
  const kind = kindWording[raw.valueKind]
  if (kind === undefined) {
    throw new Error(`theme reference: "${raw.key}" has a value kind the page doesn't know: ${raw.valueKind}`)
  }
  const range = raw.range as [number, number] | null
  return {
    key: raw.key,
    kind,
    topLevelOnly: !raw.modeSections,
    default: shapeDefault(raw.default, raw.key),
    range: range ? `${String(range[0])} to ${String(range[1])}` : null,
    doc: raw.doc,
  }
}

function groupKeys(): ThemeKeyGroup[] {
  const groups = new Map<GroupId, ThemeKeyGroup>()
  for (const raw of reference.keys) {
    if (!isGroupId(raw.group)) {
      throw new Error(`theme reference: "${raw.key}" is in a group the page doesn't know: ${raw.group}`)
    }
    let group = groups.get(raw.group)
    if (!group) {
      group = { id: raw.group, ...groupWording[raw.group], keys: [] }
      groups.set(raw.group, group)
    }
    group.keys.push(shapeKey(raw))
  }
  return [...groups.values()]
}

/** Every public key, by group, in the key table's order. */
export const themeKeyGroups: ThemeKeyGroup[] = groupKeys()

/** How many public keys a theme can set. */
export const themeKeyCount: number = reference.keys.length

/** The built-in themes, with their TOML source. */
export const builtInThemes: BuiltInTheme[] = reference.builtIns.map((theme) => ({
  id: theme.id,
  name: theme.name,
  description: theme.description,
  source: theme.source,
}))

/** Where the JSON Schema lives, as a theme file's `#:schema` line names it. */
export const themeSchemaUrl: string = reference.schemaUrl

/** Keys starting with this are reserved for per-type file colors. */
export const reservedKeyPrefix: string = reference.reservedPrefix

/**
 * The page's short example theme. Every key in it must be a real key (checked below at build time),
 * so a renamed key can't leave the page showing a file the app would flag.
 */
export const exampleTheme: string = `#:schema ${themeSchemaUrl}
name = "Forest"
accent = "#2e7d32"

[dark]
background = "#14201a"
surface = "#1c2b23"
text-muted = "#a8c0b0"
`

const knownKeys = new Set(reference.keys.map((key) => key.key))
for (const line of exampleTheme.split('\n')) {
  const key = /^([a-z-]+) =/.exec(line)?.[1]
  if (key !== undefined && !knownKeys.has(key)) {
    throw new Error(`theme reference: the example theme sets "${key}", which isn't a theme key`)
  }
}
