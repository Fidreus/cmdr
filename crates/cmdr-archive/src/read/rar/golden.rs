//! Test-only: loads the RAR fixtures and their golden manifests (schema in
//! `DETAILS.md` § Goldens), and names an `ArchiveError` the way a golden does.
//! Shared by every RAR test that holds the reader to the goldens.

use std::path::Path;
use std::sync::Arc;

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::super::error::ArchiveError;
use super::super::source::{ArchiveByteSource, BytesSource};

pub(super) const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/test-fixtures/rar");

/// A fixture file's bytes.
pub(super) fn fixture_bytes(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURE_DIR).join(name)).unwrap_or_else(|e| panic!("read fixture {name}: {e}"))
}

/// A fixture as an in-memory byte source.
pub(super) fn fixture_source(name: &str) -> Arc<dyn ArchiveByteSource> {
    Arc::new(BytesSource::new(fixture_bytes(name)))
}

/// A golden's `size` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GoldenSize {
    /// No `size` key: a directory.
    Absent,
    /// `null`: the header says the unpacked size is unknown.
    Unknown,
    Known(u64),
}

/// One entry of a golden, in archive order.
#[derive(Debug, Clone)]
pub(super) struct GoldenEntry {
    /// The RAW stored name, before `sanitize_entry_name`.
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub encrypted: bool,
    pub size: GoldenSize,
    pub mtime: Option<i64>,
    pub mode: Option<u32>,
    pub sha256: Option<String>,
    /// The `ArchiveError` variant reading this entry must fail with.
    pub error: Option<String>,
}

/// One fixture set's golden.
#[derive(Debug, Clone)]
pub(super) struct Golden {
    /// The set's first volume, the file Cmdr opens.
    pub fixture: String,
    /// `rar5` or `rar4`.
    pub format: String,
    /// The `ArchiveError` variant the whole archive must fail with.
    pub error: Option<String>,
    pub password: Option<String>,
    /// Every part's file name, for a multi-volume set.
    pub volumes: Vec<String>,
    pub entries: Vec<GoldenEntry>,
}

/// Every golden in the fixture dir, sorted by fixture.
pub(super) fn all_goldens() -> Vec<Golden> {
    let mut names: Vec<String> = std::fs::read_dir(FIXTURE_DIR)
        .expect("fixture dir exists")
        .filter_map(|entry| entry.expect("readable dir entry").file_name().into_string().ok())
        .filter(|name| name.ends_with(".expected.json"))
        .collect();
    names.sort();
    names.iter().map(|name| read_golden(name)).collect()
}

fn read_golden(file: &str) -> Golden {
    let text = std::fs::read_to_string(Path::new(FIXTURE_DIR).join(file)).expect("read golden");
    let json: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {file}: {e}"));
    let stem = file.strip_suffix(".expected.json").expect("golden suffix");
    let text_of = |key: &str| json.get(key).and_then(Value::as_str).map(str::to_owned);
    Golden {
        fixture: format!("{stem}.rar"),
        format: text_of("format").expect("a golden names its format"),
        error: text_of("error"),
        password: text_of("password"),
        volumes: json
            .get("volumes")
            .and_then(Value::as_array)
            .map(|parts| parts.iter().filter_map(Value::as_str).map(str::to_owned).collect())
            .unwrap_or_default(),
        entries: json
            .get("entries")
            .and_then(Value::as_array)
            .map(|entries| entries.iter().map(golden_entry).collect())
            .unwrap_or_default(),
    }
}

fn golden_entry(e: &Value) -> GoldenEntry {
    let flag = |key: &str| e.get(key).and_then(Value::as_bool).unwrap_or(false);
    let text = |key: &str| e.get(key).and_then(Value::as_str).map(str::to_owned);
    GoldenEntry {
        path: text("path").expect("an entry has a path"),
        is_dir: flag("is_dir"),
        is_symlink: flag("is_symlink"),
        encrypted: flag("encrypted"),
        size: match e.get("size") {
            None => GoldenSize::Absent,
            Some(Value::Null) => GoldenSize::Unknown,
            Some(size) => GoldenSize::Known(size.as_u64().expect("a numeric size")),
        },
        mtime: e.get("mtime").and_then(Value::as_i64),
        mode: e.get("mode").and_then(Value::as_u64).map(|m| m as u32),
        sha256: text("sha256"),
        error: text("error"),
    }
}

/// The variant name a golden uses for `err`.
pub(super) fn error_kind(err: &ArchiveError) -> &'static str {
    match err {
        ArchiveError::NotAnArchive => "NotAnArchive",
        ArchiveError::Corrupt(_) => "Corrupt",
        ArchiveError::Encrypted => "Encrypted",
        ArchiveError::WrongPassword => "WrongPassword",
        ArchiveError::Unsupported(_) => "Unsupported",
        ArchiveError::TooLarge(_) => "TooLarge",
        ArchiveError::NotFound(_) => "NotFound",
        ArchiveError::IsADirectory(_) => "IsADirectory",
        ArchiveError::Io(_) => "Io",
    }
}

/// Lowercase hex SHA-256, as goldens store content hashes.
pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}
