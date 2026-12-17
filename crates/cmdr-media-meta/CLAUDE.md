# cmdr-media-meta

What a photo, video, or music file says about itself: EXIF, video capture dates, and media tags, one read per file
answering every field (`MediaFacts`). Pure parsing over `Read + Seek`, plus a byte source over `Volume::read_range`. No
`tauri`, no app types, no wording. Readers: Multi-Rename's placeholders (`crates/cmdr-multi-rename` names the
vocabulary) and Ask Cmdr's `inspect_file`. Builds for wasm32; the browser demo links it but never reads.

## Module map

- `types.rs`: the vocabulary. `MediaField` (`name` / `parse` / `kind` / `source`, `ALL`), `MediaFacts::get`,
  `MediaValue`, `ReadError` (with its `io::Error` round trip), `is_media_name`.
- `read.rs`: `read_media` (any `Read + Seek`) and `read_media_from` (a `ByteSource`, cover art holed), dispatching by
  extension (photos: `cmdr-image-formats`' `exif` rows) to `photo.rs` (EXIF), `lofty` (tags), `isobmff.rs` (MP4/MOV
  dates), and `ebml.rs` (MKV/WebM); an SR2 or MEF gets no size, as it states only a thumbnail's. `holes.rs` maps cover
  art a tag parser would read only to skip; `clock.rs` turns container UTC into local time and reads text wall clocks;
  `bytes.rs` reads.
- `source.rs`: `ByteSource`, `VolumeByteSource` (the async bridge), `BlockReader` (64 KiB blocks, byte budget, holes).
- `name_date.rs`: `date_in_name`, the date a file NAME carries (pure). `read_photo` (by content) and `media_kind` serve
  `inspect_file`: one EXIF reader in the app. `photo_sniff.rs` (a child of `photo.rs`): `photo_mime`, the reader's
  signatures asked before a read, so `inspect_file` knows a RAW, AVIF, or JPEG XL is a photo.

## Must-knows

- **A field's mask name is `MediaField::name` (`exif.taken`); across IPC it's the camelCase variant (`exifTaken`).** The
  frontend keys its wording off the IPC name. ❌ Renaming either breaks saved presets or the sheet.
- **`exif.camera` says the make once**: a model starting with the make's first word stands alone (`Canon EOS R5`).
- **Text is trimmed of spaces and NULs, and blank text is no value**, in `MediaFacts::get`: readers store what the file
  says.
- **`VolumeByteSource::read_at` blocks on the runtime**: ❌ only ever call it on a blocking thread.
- **Every read is bounded**: `MAX_FETCHED_BYTES_PER_FILE` (`TooLarge`), the caller's `Deadline` (`TimedOut`), and its
  cancel flag (`Cancelled`). A reader raises them through `Read` as `ReadError::into_io` and gets them back with
  `ReadError::from_io`, never by matching message text.
- **Read a volume's file with `read_media_from`**, ❌ not `read_media` over a bare `BlockReader`: only it runs the
  cover-art pre-pass, without which an MP3's 3 MB cover is fetched.
- **No walker reads media payloads**: `mdat`, clusters, JPEG scans, PNG `IDAT`s, and JPEG XL codestreams are seeked
  past, never read. Decompressed metadata (JPEG XL's `brob`) is capped too. `kamadak-exif`'s own container code reads
  them, so it runs on HEIF only (`DETAILS.md` § The readers).
- **Dates are local wall-clock time.** Written wall times (EXIF, Apple's creation date, `DATE_RECORDED`) stay as
  written; container UTC (`mvhd`, `DateUTC`) goes through `clock.rs`'s injected `ToLocal`.
- **`MediaFacts` holds more than the placeholders read** (exposure, aperture, GPS, for the agent). ❌ A new field is not
  a new `MediaField`: that vocabulary is the sheet's, human-owned.
- **Every extension `is_media_name` counts has a reader in `format_of`** (`every_media_extension_has_a_reader`): a name
  counted as media but unread would say "no date taken", a quiet lie.

Formats, costs per file, and decisions: `DETAILS.md`.
