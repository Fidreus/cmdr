# cmdr-image-formats

THE one table of picture and camera RAW formats Cmdr names by extension (`IMAGE_FORMATS`), with what each part of Cmdr
does with each format. No dependencies, so every consumer can read it, `cmdr-about` included.

## Module map

- **lib.rs**: the whole crate. `ImageFormat` (extension, `ImageFamily`, and the capabilities `exif`, `indexed`,
  `states_size`), the table, the `image_format` lookup, and the tests that keep the table well-formed.

## Consumers

- `cmdr-media-meta`: `exif` decides what Multi-Rename and `inspect_file` read as a photo; `states_size` drops a
  thumbnail's size (SR2, MEF).
- `cmdr-index`: `indexed` plus the family decide what the image index enriches and how a RAW pairs with its JPEG.
- `cmdr-about`: every row claims `Image` in the Kind row.
- `cmdr-search`: ⌘F's "photos" type is the `exif` rows plus `gif` (`PHOTOS_PATTERN`).
- The viewer's F3 banner (`binary-warning.ts`): every row warns as an image; its test reads `lib.rs`'s
  `ImageFormat::picture("…")` / `raw("…")` calls, so keep rows in that shape.
- The app's `inspect_file`: `states_size` drops a thumbnail's size from an image row. (Which bytes are a photo is
  content, `cmdr_media_meta::photo_mime`, not this table.)
- Each consumer has a test that walks the table, so a new row reaches all of them or fails.

## Must-knows

- ❌ **No consumer keeps its own list of picture extensions.** A consumer that can do less with a format gets a
  capability field here.
- ❗ **`indexed` is measured, not assumed.** A RAW needs samples that decode at full size through the index's own decode
  on your macOS, in under about 2 GB (try its BIGGEST camera); older macOS versions needn't be tried (a file they can't
  decode is recorded as failed). A picture format has to decode on every supported macOS. `DETAILS.md` § What the index
  decodes.
- **The viewer's content classifier isn't a consumer**: it decides by magic bytes, and only for what WKWebView renders.
  `DETAILS.md`.
- The public surface is capped by `index-crate-isolation` (four items); no `tauri` in the tree.

Why its own crate, how each capability was decided, and the evidence: `DETAILS.md`.
