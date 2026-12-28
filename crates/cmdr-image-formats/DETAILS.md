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

The index's Vision backend decodes with `CGImageSource::with_data`, then a thumbnail at index 0 (long edge at most 3,072
px). With no hint, ImageIO picks the decoder from the bytes alone, and many a TIFF-shaped RAW reads as plain TIFF: its
small embedded thumbnail, or nothing. For those formats the index names the type (`kCGImageSourceTypeIdentifierHint`),
and falls back to the bytes when that yields nothing. Which formats, and the identifiers:
`crates/cmdr-index/src/media_index/raw_types.rs`.

Measured on macOS 27.0.1 (M1), 2026-12-28, over raw.pixls.us samples through the index's own decode
(`crates/cmdr-index/src/media_index/backend/vision/raw_formats_bench.rs`, which says how to run it again). "Full" is the
whole picture, up to the 3,072 px cap; the MB are the test process's peak memory footprint in the decode that counts.
The cameras marked † were measured the same way on macOS 27.2.1, the same day.

**What a RAW costs depends on where its picture comes from.** Most answer with a big JPEG or thumbnail the camera
stored, in a few hundred MB at any size. ARW and RWL (like RW2, SR2, SRF, and ERF) are developed from the sensor's data,
at 90 to 140 MB per megapixel, so a 24-megapixel ARW can pass 2 GB. Those two get a size check from the file's header
(`vision/raw_size_check.rs`): up to 14 megapixels they're developed, above it the index reads the preview the camera
stored, 1,616 to 1,920 px wide. That's enough for labels and for text of a fair size; small print in such a photo goes
unread.

Indexed, and needs the hint:

- **NEF**: D40 160 px → full (96 MB), Z6 III fails → full (134 MB), D850† full (390 MB).
- **ARW**: A100 fails → full (869 MB), FX3 fails → full (1,314–1,660 MB). Above the size check, developing would take
  2,530 MB (A7 III†, 24 megapixels), 1,920 (A7 IV†), 2,260 (A7R III†), 2,690 (A1†), and 3,180 (A7R V†, 61 megapixels);
  the previews take 95–440 MB.
- **PEF**: K10D and K-x fail → full (140 and 161 MB), 645Z† full (380 MB), K-1 pixel shift† full (580 MB).
- **SRW**: NX10 fails → full (209 MB). NX500 and NX1† fail either way, as did an EK-GN120 (Galaxy NX) on macOS 27.2.1.
- **NRW**: P7000 and B700 fail → full (147 and 259 MB).
- **SR2**: DSC-R1 fails → full (896 MB). **SRF**: DSC-F828 fails → full (760 MB). One camera each is all there is.
- **ERF**: R-D1 and R-D1s 160 px → full (605 and 569 MB).

Indexed, and full without a hint (the hint changes nothing, so they get none):

- **DNG**: Galaxy S10 (84 MB), EOS 5D Mark III (a 1.6-megapixel crop, 204 MB).
- **CR2**: EOS 30D (1,025 MB). **CR3**: EOS M50 (255 MB), EOS R8 (2,024 MB).
- **RAF**: X-S10 (1,067 MB). FinePix F700 fails either way.
- **ORF**: E-520 (783 MB). **RW2**: FZ28 (1,113 MB), LX3 (796 MB). **RWL**: D-LUX 5 (751 MB), C Typ 112 (1,038 MB).
  Above the size check, developing a D-Lux 7† (17 megapixels) would take 2,390 MB; its preview takes 100 MB.
- **3FR**: CFV-50c (1,316 MB), X2D 100C and CFV 100C† (593–623 MB, a 3,888 px picture the camera stored; with the hint
  2,450–3,900 MB, so ❌ never hint it), X1D† 1,440 px (271 MB). An H4D† stores only 320 px, which `picture_from` turns
  down as a stamp.

Not indexed:

- **FFF**: 1,217–1,295 px without the hint. With it, full, but the 100-megapixel X2D 100C peaks at 2,570–2,770 MB, above
  the 2,024 MB of the costliest one above; the H5D-40 takes 1,290–1,370 MB. `kCGImageSourceShouldCache` off and
  `kCGImageSourceSubsampleFactor` don't lower that peak.
- **DCR**: DCS Pro SLR/n fails → full, but DCS760C gives 380 px without the hint and fails with it.
- **MEF** (ZD): 192 px either way. **KDC** (P712, Z981) and **GPR** (HERO8, HERO11): fail either way. macOS has no type
  for these three, so the hint tried was Kodak's for KDC and DNG's for MEF and GPR.

**Decision**: `indexed` is what decodes at full size on the macOS it was measured on, for at least one camera, without a
sample that yields only its thumbnail, and within about 2 GB, or behind a check that keeps it there (pinned by
`the_index_enriches_exactly_its_measured_formats`). **Why**: a camera or an older macOS that can't decode a file records
it as failed, which costs nothing, but a thumbnail stores text and labels read off a postage stamp. A picture format has
the stricter rule, every macOS Cmdr supports: AVIF (macOS 13) and JPEG XL (macOS 14) aren't decodable on 10.15.

## The viewer is not a consumer

Its content classifier, that is. The F3 banner's name list (`binary-warning.ts`) is one: its test reads every row.

`cmdr-viewer`'s `content_kind.rs` classifies by magic bytes, never the extension (a `.jpg` that's really a PDF/HTML
polyglot must never reach an `<embed>`), and only for formats WKWebView renders in `<img>`. Neither half is an extension
question, so a capability here couldn't drive it.

## The public surface is capped

Four root promises (`IMAGE_FORMATS`, `ImageFormat`, `ImageFamily`, `image_format`), with no public module
(`scripts/check/checks/index-crate-isolation-ceilings.go`). A new capability is a field on `ImageFormat`, not a new
item; argue a new item here before raising the ceiling.
