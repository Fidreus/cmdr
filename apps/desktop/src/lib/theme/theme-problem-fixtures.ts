/**
 * One sample of every theme problem variant (Rust's closed enum and the frontend union), with the
 * English the status line words it as. The `satisfies` makes a new variant a compile error here
 * until it has a sample and its words. Test-only.
 */

import type { AnyThemeProblem } from './theme-problems'

type ProblemType = AnyThemeProblem['kind']['type']

interface Sample {
  problem: AnyThemeProblem
  text: string
}

const at = { line: 12, column: 5 }

export const PROBLEM_SAMPLES = {
  syntaxProblem: {
    problem: { at, kind: { type: 'syntaxProblem' } },
    text: 'Line 12, column 5: This isn’t valid TOML. Check for a missing quote or bracket, or a key that appears twice.',
  },
  unknownKey: {
    problem: { at, kind: { type: 'unknownKey', key: 'txet-muted', suggestion: 'text-muted' } },
    text: 'Line 12, column 5: Cmdr doesn’t know txet-muted. Did you mean text-muted?',
  },
  badColor: {
    problem: { at, kind: { type: 'badColor', key: 'surface', value: 'blue-ish' } },
    text: 'Line 12, column 5: surface needs a color like #4b8fe0, and blue-ish isn’t one.',
  },
  mustBeOpaque: {
    problem: { at, kind: { type: 'mustBeOpaque', key: 'background' } },
    text: 'Line 12, column 5: background needs a solid color, since it also fills the window. Drop the transparency.',
  },
  badFontStack: {
    problem: { at, kind: { type: 'badFontStack', key: 'pane-font', value: 'url(x)' } },
    text: 'Line 12, column 5: pane-font takes a list of font names in quotes, ending in a generic family like monospace. url(x) doesn’t fit that.',
  },
  outOfRange: {
    problem: { at, kind: { type: 'outOfRange', key: 'pane-font-size', min: 9, max: 24 } },
    text: 'Line 12, column 5: pane-font-size takes a whole number from 9 to 24.',
  },
  badValue: {
    problem: { at, kind: { type: 'badValue', key: 'appearance', expected: 'appearance' } },
    text: 'Line 12, column 5: appearance takes light, dark, or system, in quotes.',
  },
  notAllowedInSection: {
    problem: { at, kind: { type: 'notAllowedInSection', key: 'pane-font', section: 'dark' } },
    text: 'Line 12, column 5: pane-font can’t go under [dark]. Move it to the top of the file, above every section.',
  },
  unknownBuiltIn: {
    problem: { at: null, kind: { type: 'unknownBuiltIn', id: 'neon' } },
    text: 'Cmdr has no built-in theme called neon.',
  },
  reservedKey: {
    problem: { at, kind: { type: 'reservedKey', key: 'file-type-image' } },
    text: 'Line 12, column 5: file-type-image is reserved for per-type colors, which a later version adds. Cmdr checks it but doesn’t use it yet.',
  },
  tooManyProblems: {
    problem: { at: null, kind: { type: 'tooManyProblems', omitted: 3 } },
    text: '3 more problems aren’t listed. Fix these first.',
  },
  emptyFile: {
    problem: { at: null, kind: { type: 'emptyFile' } },
    text: 'The theme file is empty, so Cmdr keeps your last good theme.',
  },
  tooLarge: {
    problem: { at: null, kind: { type: 'tooLarge', maxBytes: 262_144 } },
    text: 'The theme file is bigger than 262.14 kB, so Cmdr keeps your last good theme.',
  },
  notText: {
    problem: { at: null, kind: { type: 'notText' } },
    text: 'The theme file isn’t plain text, so Cmdr keeps your last good theme. Save it as UTF-8 text.',
  },
  notAFile: {
    problem: { at: null, kind: { type: 'notAFile' } },
    text: 'The selected theme isn’t a file Cmdr can read. Pick another theme.',
  },
  unreadable: {
    problem: { at: null, kind: { type: 'unreadable' } },
    text: 'Cmdr can’t open the theme file right now, so it keeps your last good theme. Check that you can open it yourself.',
  },
  fileMissing: {
    problem: { at: null, kind: { type: 'fileMissing' } },
    text: 'The theme file is gone, so Cmdr keeps your last good theme. Put it back or pick another theme.',
  },
  fileRenamed: {
    problem: { at: null, kind: { type: 'fileRenamed', newName: 'ocean-2.toml' } },
    text: 'The theme file is now called ocean-2.toml. Pick it again in the Theme list to keep using it.',
  },
  missingAtStartup: {
    problem: { at: null, kind: { type: 'missingAtStartup' } },
    text: 'The theme file wasn’t there when Cmdr started. Put it in the themes folder or pick another theme.',
  },
  folderMissing: {
    problem: { at: null, kind: { type: 'folderMissing' } },
    text: 'There’s no themes folder yet. Choose “Open themes folder”, add your file, then run “Reload theme”.',
  },
  tooManyFiles: {
    problem: { at: null, kind: { type: 'tooManyFiles', maxFiles: 200 } },
    text: 'The themes folder holds more theme files than the list can show, so the list shows the first 200.',
  },
  fontNotInstalled: {
    problem: { at, kind: { type: 'fontNotInstalled', key: 'pane-font', stack: '"Fira Code", monospace' } },
    text: 'Line 12, column 5: pane-font names fonts that aren’t installed ("Fira Code", monospace), so Cmdr uses a fallback font.',
  },
  lowContrast: {
    problem: {
      at,
      kind: { type: 'lowContrast', pair: 'mutedText', ratio: 3.21, minimum: 4.5, keys: ['text-muted', 'background'] },
    },
    text: 'Line 12, column 5: Contrast for sizes and dates is 3.2:1, and 4.5:1 or more reads comfortably. Adjust text-muted and background.',
  },
} satisfies Record<ProblemType, Sample>
