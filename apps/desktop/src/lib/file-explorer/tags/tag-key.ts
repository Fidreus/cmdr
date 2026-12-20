/**
 * `name`'s comparison key: NFC, lowercased, with the full case folds `toLowerCase` leaves apart
 * (the long s, sharp s, final sigma). Mirrors `cmdr_fs::finder_tags::tag_key`
 * (`cmdr_fs::name_fold::fold_name`), which matches Finder's own rule: two tag names are one tag
 * when they differ only in case or Unicode form (`crates/cmdr-fs/DETAILS.md` § "Finder tag names").
 */
export function tagKey(name: string): string {
  return name.normalize('NFC').toLowerCase().replaceAll('ſ', 's').replaceAll('ß', 'ss').replaceAll('ς', 'σ')
}
