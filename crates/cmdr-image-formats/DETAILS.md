# cmdr-image-formats details

## Why one table

Before this crate, four lists said what a picture is, and they disagreed: `cmdr-media-meta`'s photo extensions (31), the
image index's `IMAGE_EXTS` + `RAW_EXTS` (20), `cmdr-about`'s camera RAWs (10) plus its own image match, and the viewer's
magic bytes. A RAW Multi-Rename read (an NRW, a 3FR) had no Kind row in About, and each new format had to be added in up
to four places. Now a format is one row, and what a consumer can do with it is a capability on that row.

## Why its own crate

- **Dependency direction.** The readers are `cmdr-media-meta` and `cmdr-index` (both on `cmdr-fs`) and `cmdr-about` (no
  `cmdr-*` dependency at all: pure, fuzzed, linked by the browser demo). The table has to sit below all three.
- **Why not `cmdr-fs`.** `cmdr-about` would link bundled SQLite, tokio, and the host primitives to name 37 extensions,
  and so would the fuzz target that reaches it.
- **Why not `cmdr-media-meta`.** It carries `kamadak-exif`, `lofty`, and `cmdr-fs`; the same objection.

## The capabilities

- **`exif`**: `cmdr-media-meta` has a reader for the format (`read_photo`, by content). Every `exif` row reads as a
  photo in `media_kind` and `is_media_name`, and nothing else does
  (`a_picture_reads_as_a_photo_exactly_when_the_format_table_says_its_exif_is_read`).
- **`states_size`**: the size the file states is the photo's. False for SR2 and MEF, which state only a thumbnail's
  (`crates/cmdr-media-meta/DETAILS.md` § The readers has the measurement). `read_media` and `inspect_file`'s image row
  drop their size.
- **`indexed`**: the image index enriches the format (`cmdr-index`'s `predicate.rs`). The family (`Picture` or
  `CameraRaw`) decides how it pairs: a RAW beside a same-stem JPEG defers to the JPEG.
- **No capability (`ico`, `psd`)**: a picture About claims, which nothing reads.

## What the index decodes

The index's Vision backend decodes with `CGImageSource::with_data` and no type hint, then a thumbnail at index 0. So
ImageIO picks the decoder from the bytes alone, and a TIFF-shaped RAW reads as plain TIFF: at best its small embedded
thumbnail, at worst nothing.

Measured on macOS 27.2.1 with one raw.pixls.us sample per format, through a Swift harness doing exactly that decode
(thumbnail at max 1,600 px), 2026-12-17:

- **Full decode, no hint**: CR3 (EOS M50), RAF (X-T30), ORF (E-M10), RW2 (DC-GH5), RWL (Leica C), 3FR (CF132).
- **Only the embedded TIFF thumbnail, no hint** (96–1,168 px wide): DCR, ERF, FFF, KDC, MEF.
- **Failed, no hint**: NRW (B700), SR2 (DSC-R1), SRF (DSC-F828), GPR (HERO8), and also two the index already enriches,
  PEF (645D) and SRW (EK-GN120).
- **With the extension's UTI as `kCGImageSourceTypeIdentifierHint`**: NRW, PEF, SR2, SRF, ERF, FFF, RWL, 3FR all decode
  full size; SRW, DCR, and GPR still fail (camera or codec not supported), KDC and MEF stay thumbnails.

**Decision**: `indexed` stays exactly the 20 formats the index enriched before (pinned by
`the_index_enriches_exactly_its_measured_formats`). **Why**: the new RAWs mostly don't decode through the index's
hint-less path, and AVIF (macOS 13) and JPEG XL (macOS 14) aren't decodable on every macOS Cmdr supports (10.15 and up),
even though ImageIO on 27.2 decodes an AVIF fine. Passing the extension's UTI as a type hint would fix PEF and most new
RAWs; that's an index change of its own, measured and argued there first.

## The viewer is not a consumer

Its content classifier, that is. The F3 banner's name list (`binary-warning.ts`) is one: its test reads every row.

`cmdr-viewer`'s `content_kind.rs` classifies by magic bytes, never the extension (a `.jpg` that's really a PDF/HTML
polyglot must never reach an `<embed>`), and only for formats WKWebView renders in `<img>`. Neither half is an extension
question, so a capability here couldn't drive it.

## The public surface is capped

Four root promises (`IMAGE_FORMATS`, `ImageFormat`, `ImageFamily`, `image_format`), with no public module
(`scripts/check/checks/index-crate-isolation-ceilings.go`). A new capability is a field on `ImageFormat`, not a new
item; argue a new item here before raising the ceiling.
