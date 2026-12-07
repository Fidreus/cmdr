/**
 * Where an open-with rule meets the archive Enter setting. A rule says which app opens a type,
 * the Enter setting whether Enter opens it at all: on a type whose Enter browses (`.zip` set to
 * Browse), the rule applies to Open in app (⇧⏎) and Open, never to Enter. The menu's rule toast
 * and the Settings card read these to say so, live.
 */

import { getSetting } from '#lib/settings/index.js'
import { shortcutAsText } from '#lib/shortcuts/reactive-shortcuts.svelte.js'
import {
  enterActionForFileExtension,
  enterBehaviorFromSettings,
  type EnterBehaviorByFormat,
} from '#lib/file-explorer/pane/opening/archive-enter-policy.js'

/** The Enter setting for every format, as it stands now. */
export function liveEnterBehavior(): EnterBehaviorByFormat {
  return enterBehaviorFromSettings(getSetting)
}

/** Which of `extensions` (no dot) Enter browses inside under `behavior`, in their order. Pure. */
export function extensionsEnterBrowses(extensions: readonly string[], behavior: EnterBehaviorByFormat): string[] {
  return extensions.filter((extension) => enterActionForFileExtension(extension, behavior) === 'browse')
}

/** Whether Enter browses inside files with this extension (no dot), by today's Enter setting. */
export function enterBrowsesExtension(extension: string): boolean {
  return extensionsEnterBrowses([extension], liveEnterBehavior()).length > 0
}

/**
 * The key that runs Open in app right now, for a toast to name, or `undefined` once none does.
 * ❗ Read live, ❌ never a literal ⇧⏎: it's rebindable in Settings > Shortcuts, and removable.
 */
export function openInAppShortcut(): string | undefined {
  return shortcutAsText('nav.openInDefaultApp', 'toast')
}
