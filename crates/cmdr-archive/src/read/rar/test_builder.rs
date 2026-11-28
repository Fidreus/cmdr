//! Test-only RAR 5 writer for shapes no real tool makes: hostile headers (an
//! overlong vint, an overrunning extra record, a zero-size header), archives
//! with thousands of entries, and exact layouts the read-ahead test counts. It
//! writes stored data only; real archives come from `test-fixtures/rar/`.

/// Encodes `value` as a minimal vint.
pub(crate) fn vint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// Frames a header body (type, flags, and the rest) with its size vint and CRC.
pub(crate) fn frame(body: &[u8]) -> Vec<u8> {
    framed_with_size(&vint(body.len() as u64), body)
}

/// Frames `body` behind an explicit size field, so a test can write a padded or
/// overlong one; the CRC covers it, as RAR's does.
pub(crate) fn framed_with_size(size_field: &[u8], body: &[u8]) -> Vec<u8> {
    let mut covered = size_field.to_vec();
    covered.extend_from_slice(body);
    let mut out = crc32fast::hash(&covered).to_le_bytes().to_vec();
    out.extend_from_slice(&covered);
    out
}

/// One stored file (or directory) to write.
pub(crate) struct File<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub is_dir: bool,
    /// Unix `st_mode` bits, written with host OS Unix.
    pub mode: u32,
    pub mtime: u32,
    /// Extra records, already encoded (each `size`, `type`, data).
    pub extra: Vec<u8>,
    /// Write the data CRC32 into the header.
    pub crc: bool,
    /// The header flags to OR in (for example the split flags).
    pub header_flags: u64,
    /// The compression information vint (0: version 0, stored, not solid).
    pub compression: u64,
    /// The unpacked size to claim, when it isn't the data's length.
    pub unpacked: Option<u64>,
    /// Set file flag 0x8: the unpacked size is unknown.
    pub unknown_size: bool,
}

impl<'a> File<'a> {
    pub(crate) fn stored(name: &'a str, data: &'a [u8]) -> Self {
        Self {
            name,
            data,
            is_dir: false,
            mode: 0o644,
            mtime: 1_704_161_045,
            extra: Vec::new(),
            crc: true,
            header_flags: 0,
            compression: 0,
            unpacked: None,
            unknown_size: false,
        }
    }
}

/// A RAR 5 archive under construction.
pub(crate) struct Builder {
    out: Vec<u8>,
}

impl Builder {
    /// The signature plus a plain main header.
    pub(crate) fn new() -> Self {
        let mut builder = Self {
            out: crate::boundary::RAR5_SIGNATURE.to_vec(),
        };
        builder.raw(&frame(&[1, 0, 0]));
        builder
    }

    /// The signature alone, for a test that writes its own first header.
    pub(crate) fn bare() -> Self {
        Self {
            out: crate::boundary::RAR5_SIGNATURE.to_vec(),
        }
    }

    pub(crate) fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.out.extend_from_slice(bytes);
        self
    }

    /// A file header plus its stored data.
    pub(crate) fn file(&mut self, file: &File<'_>) -> &mut Self {
        let header = file_header(file);
        self.raw(&header);
        self.raw(file.data)
    }

    pub(crate) fn end(&mut self) -> &mut Self {
        self.raw(&frame(&[5, 0, 0]))
    }

    pub(crate) fn build(&self) -> Vec<u8> {
        self.out.clone()
    }
}

/// A file header for `file`, framed, without its data.
pub(crate) fn file_header(file: &File<'_>) -> Vec<u8> {
    let mut specific = Vec::new();
    let file_flags =
        u64::from(file.is_dir) | 0x2 | if file.crc { 0x4 } else { 0 } | if file.unknown_size { 0x8 } else { 0 };
    specific.extend(vint(file_flags));
    specific.extend(vint(file.unpacked.unwrap_or(file.data.len() as u64)));
    specific.extend(vint(u64::from(file.mode)));
    specific.extend(file.mtime.to_le_bytes());
    if file.crc {
        specific.extend(crc32fast::hash(file.data).to_le_bytes());
    }
    specific.extend(vint(file.compression));
    specific.extend(vint(1)); // host OS: Unix
    specific.extend(vint(file.name.len() as u64));
    specific.extend(file.name.as_bytes());

    let mut flags = file.header_flags | 0x2;
    if !file.extra.is_empty() {
        flags |= 0x1;
    }
    let mut body = vint(2);
    body.extend(vint(flags));
    if !file.extra.is_empty() {
        body.extend(vint(file.extra.len() as u64));
    }
    body.extend(vint(file.data.len() as u64));
    body.extend(specific);
    body.extend(&file.extra);
    frame(&body)
}

/// One extra record: `size` (from the type on), `type`, data.
pub(crate) fn record(kind: u64, data: &[u8]) -> Vec<u8> {
    let mut inner = vint(kind);
    inner.extend_from_slice(data);
    let mut out = vint(inner.len() as u64);
    out.extend(inner);
    out
}
