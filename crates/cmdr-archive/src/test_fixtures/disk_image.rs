//! Real disk images, a dozen KB each, from `hdiutil create -srcfolder` on macOS 27.0.1. Each
//! holds `hello.txt` (0755, with the attribute `com.example.note`), `Folder/{inner,big}.txt`,
//! `link` to `hello.txt`, `escape` to `../../outside`, `a\b:c.txt`, and `é.txt`.

/// HFS+, packed with LZFSE.
pub const DISK_IMAGE_HFS: &[u8] = include_bytes!("../read/disk_image/fixtures/hfs-lzfse.dmg");
/// APFS, packed with LZFSE.
pub const DISK_IMAGE_APFS: &[u8] = include_bytes!("../read/disk_image/fixtures/apfs-lzfse.dmg");
