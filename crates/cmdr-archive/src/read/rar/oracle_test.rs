//! The RAR fixture oracle: turns every fixture in `test-fixtures/rar/` into a golden
//! manifest (`<first volume minus .rar>.expected.json`) from what `lsar` lists and
//! `unar` extracts, and cross-checks that against `7z` and `bsdtar` where they read
//! the fixture. The goldens are checked in; tests compare Cmdr against them and never
//! need these tools (`DETAILS.md` § Fixtures for the schema and the provenance list).
//!
//! - `rar_oracle_regenerate` (`#[ignore]`, needs the tools): derives the patched
//!   fixtures, runs the oracles, rewrites every golden. Run it with
//!   `cargo nextest run -p cmdr-archive rar_oracle --run-ignored all`; a second run
//!   must leave the tree unchanged.
//! - `rar_goldens_cover_every_fixture` (always runs): every fixture set has a
//!   golden and vice versa, and every patched fixture still equals its recipe's output.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::fixture_patches::PATCHES;
use super::oracle_test_support::{EXPECTATIONS, Expect, KNOWN_GAPS};

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/test-fixtures/rar");

/// The `ArchiveError` variants a golden may name.
const ERROR_KINDS: &[&str] = &[
    "Corrupt",
    "Unsupported",
    "TooLarge",
    "Encrypted",
    "WrongPassword",
    "MissingVolume",
];

/// Independent bodies a fixture's source ships for its members: `(fixture, entry, file)`.
/// rar-codec's set came with the two input files RARLAB's `Rar.exe` packed.
const EXPECTED_BODIES: &[(&str, &str, &str)] = &[
    ("rgx5_mv.part01.rar", "note.txt", "rgx5_mv.note.expected"),
    ("rgx5_mv.part01.rar", "body.txt", "rgx5_mv.body.expected"),
];

fn fixture_path(name: &str) -> PathBuf {
    Path::new(FIXTURE_DIR).join(name)
}

/// Every archive file in the fixture dir (volumes included), sorted.
fn archive_files() -> Vec<String> {
    let mut names: Vec<String> = cmdr_fs::dir_read::read_dir(FIXTURE_DIR)
        .expect("fixture dir exists")
        .map(|entry| {
            entry
                .expect("readable dir entry")
                .file_name()
                .into_string()
                .expect("UTF-8 fixture name")
        })
        .filter(|name| name.ends_with(".rar") || old_style_volume_number(name).is_some())
        .collect();
    names.sort();
    names
}

/// `.r00`–`.r99`: the old-style continuation volumes.
fn old_style_volume_number(name: &str) -> Option<u32> {
    let (_, ext) = name.rsplit_once('.')?;
    let digits = ext.strip_prefix('r')?;
    (digits.len() == 2).then(|| digits.parse().ok()).flatten()
}

/// A later volume of a set: `.partN.rar` with N > 1, or an old-style `.rNN`.
fn is_continuation(name: &str) -> bool {
    if old_style_volume_number(name).is_some() {
        return true;
    }
    let Some(stem) = name.strip_suffix(".rar") else {
        return false;
    };
    let Some((_, part)) = stem.rsplit_once(".part") else {
        return false;
    };
    part.parse::<u32>().is_ok_and(|n| n > 1)
}

fn first_volumes() -> Vec<String> {
    archive_files()
        .into_iter()
        .filter(|name| !is_continuation(name))
        .collect()
}

fn golden_name(first_volume: &str) -> String {
    format!(
        "{}.expected.json",
        first_volume.strip_suffix(".rar").expect("first volumes end in .rar")
    )
}

fn format_of(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"Rar!\x1a\x07\x01\x00") {
        "rar5"
    } else if bytes.starts_with(b"Rar!\x1a\x07\x00") {
        "rar4"
    } else {
        panic!("not a RAR signature")
    }
}

fn expectation(fixture: &str) -> Option<&'static Expect> {
    EXPECTATIONS.iter().find(|e| e.fixture == fixture)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Runs an oracle tool in UTC (so `lsar` and `7z` print DOS times as the wall clock
/// they store) with no stdin, so a password prompt can't hang the run.
///
/// Each run gets [`TOOL_TIMEOUT`]: `bsdtar` 3.5.3 (libarchive 3.7.4) spins forever on
/// some fixtures (`rar5_dirdata`), so a stuck tool counts as a failed run. Stdout
/// goes to a temp file and stderr nowhere, so a chatty tool can't fill a pipe.
fn run(tool: &str, args: &[&str]) -> Ran {
    let out = tempfile::tempfile().expect("temp file");
    let mut child = Command::new(tool)
        .args(args)
        .env("TZ", "UTC")
        .stdin(Stdio::null())
        .stdout(out.try_clone().expect("temp file handle"))
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("oracle tool `{tool}` didn't run ({e}); install it (DETAILS.md § Fixtures)"));
    let mut waited = Duration::ZERO;
    let code = loop {
        if let Some(status) = child.try_wait().expect("wait on oracle tool") {
            break Some(status.code().unwrap_or(-1));
        }
        if waited >= TOOL_TIMEOUT {
            child.kill().expect("stop a stuck oracle tool");
            child.wait().expect("reap a stopped oracle tool");
            break None;
        }
        // allowed-test-sleep: polling a child process for exit, capped by TOOL_TIMEOUT
        std::thread::sleep(POLL);
        waited += POLL;
    };
    let mut stdout = Vec::new();
    let mut out = out;
    out.seek(SeekFrom::Start(0)).expect("rewind temp file");
    out.read_to_end(&mut stdout).expect("read tool output");
    Ran { code, stdout }
}

const TOOL_TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(5);

/// One oracle run: `code` is `None` when it hit [`TOOL_TIMEOUT`].
struct Ran {
    code: Option<i32>,
    stdout: Vec<u8>,
}

impl Ran {
    fn ok(&self) -> bool {
        self.code == Some(0)
    }
}

/// One entry as `lsar -json` lists it.
struct Listed {
    index: String,
    path: String,
    is_dir: bool,
    symlink_target: Option<String>,
    hardlink_target: Option<String>,
    size: Option<u64>,
    mtime: Option<i64>,
    mode: Option<u64>,
    encrypted: bool,
}

fn password_args(password: Option<&str>) -> Vec<&str> {
    password.map_or_else(Vec::new, |p| vec!["-p", p])
}

fn lsar_json(path: &Path, password: Option<&str>) -> Value {
    let mut args = password_args(password);
    args.extend(["-json", path.to_str().expect("UTF-8 path")]);
    let out = run("lsar", &args);
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("lsar -json on {}: {e}", path.display()))
}

fn lsar_entries(json: &Value) -> Vec<Listed> {
    let entries = json["lsarContents"].as_array().cloned().unwrap_or_default();
    entries.iter().map(listed).collect()
}

fn listed(e: &Value) -> Listed {
    let flag = |key: &str| e[key].as_bool().unwrap_or(false);
    // RAR5 redirection types 1–3 are symlinks and junctions, 4–5 hardlinks and file
    // copies; RAR4 only knows Unix symlinks.
    let redirection = e["RAR5RedirectionType"].as_u64();
    let destination = e["XADLinkDestination"].as_str().map(str::to_owned);
    let is_hardlink = matches!(redirection, Some(4 | 5)) || flag("XADIsHardLink");
    let is_symlink = !is_hardlink && (flag("XADIsLink") || matches!(redirection, Some(1..=3)));
    // Unix hosts (RAR5 OS 1, RAR4 OS 3) record a mode; Windows and DOS record none.
    let mode = match (e["RAR5OS"].as_u64(), e["RAROS"].as_u64()) {
        (Some(1), _) => e["RAR5Attributes"].as_u64(),
        (_, Some(3)) => e["RARAttributes"].as_u64(),
        _ => None,
    }
    .map(|attributes| attributes & 0o777);
    let mtime = e["XADLastModificationDate"].as_str().map(|s| {
        jiff::Timestamp::strptime("%Y-%m-%d %H:%M:%S %z", s)
            .unwrap_or_else(|err| panic!("lsar date {s}: {err}"))
            .as_second()
    });
    Listed {
        index: e["XADIndex"].as_u64().expect("XADIndex").to_string(),
        path: e["XADFileName"].as_str().expect("XADFileName").to_owned(),
        is_dir: flag("XADIsDirectory"),
        // A RAR4 symlink keeps its target as its data, which `lsar` doesn't list: an
        // empty target tells the caller to read the data in.
        symlink_target: is_symlink.then(|| destination.clone().unwrap_or_default()),
        hardlink_target: is_hardlink.then_some(destination).flatten(),
        size: e["XADFileSize"].as_u64(),
        mtime,
        mode,
        encrypted: flag("XADIsEncrypted"),
    }
}

fn unar_bytes(path: &Path, password: Option<&str>, index: &str) -> Vec<u8> {
    let mut args = password_args(password);
    args.extend(["-q", "-o", "-", "-i", path.to_str().expect("UTF-8 path"), index]);
    run("unar", &args).stdout
}

/// `lsar -t` on one entry: does it extract with a good checksum?
fn lsar_tests_ok(path: &Path, password: Option<&str>, index: &str) -> bool {
    let mut args = password_args(password);
    args.extend(["-t", "-i", path.to_str().expect("UTF-8 path"), index]);
    run("lsar", &args).ok()
}

/// One entry as `7z l -slt` lists it.
struct SevenZEntry {
    path: String,
    is_dir: bool,
    size: Option<u64>,
    mtime: Option<i64>,
    stored: bool,
    /// The low nine bits of a Unix host's `-rw-r--r--` attributes.
    mode: Option<u64>,
    encrypted: bool,
}

/// `-rw-r--r--` as permission bits.
fn mode_of(attributes: &str) -> Option<u64> {
    let bits = attributes.trim().get(1..10)?;
    Some(
        bits.chars()
            .enumerate()
            .filter(|(_, c)| *c != '-')
            .fold(0, |mode, (at, _)| mode | (1 << (8 - at))),
    )
}

/// The listing of a fixture `lsar` can't list whole, from `7z` (see
/// `Expect::listed_by_7z`): `index` is empty, which no `lsar -t` accepts, so the
/// content falls back to RARLAB's `rar p`. Only regular files: the fixtures
/// that need it hold nothing else.
fn listed_from_7z(entries: &[SevenZEntry]) -> Vec<Listed> {
    entries
        .iter()
        .map(|e| Listed {
            index: String::new(),
            path: e.path.clone(),
            is_dir: e.is_dir,
            symlink_target: None,
            hardlink_target: None,
            size: e.size,
            mtime: e.mtime,
            mode: e.mode,
            encrypted: e.encrypted,
        })
        .collect()
}

/// A numbered set's part file names beside `first` (`name.part1.rar`), as far
/// as they exist.
fn numbered_parts(first: &str) -> Vec<String> {
    let stem = first.strip_suffix("1.rar").expect("a numbered first part");
    (1..)
        .map(|n| format!("{stem}{n}.rar"))
        .take_while(|name| fixture_path(name).exists())
        .collect()
}

/// `7z l -slt`, entry for entry in archive order; `Err` when 7z can't list it.
fn sevenz_entries(path: &Path, password: Option<&str>) -> Result<Vec<SevenZEntry>, String> {
    let pw = format!("-p{}", password.unwrap_or("no_password"));
    let out = run("7z", &["l", "-slt", &pw, path.to_str().expect("UTF-8 path")]);
    if !out.ok() {
        return Err(format!("7z l exits {:?}", out.code));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // Entry blocks follow the `----------` line, one `Key = Value` per line; a key
    // seen twice starts the next entry.
    let mut blocks: Vec<BTreeMap<&str, &str>> = Vec::new();
    for line in text.lines().skip_while(|line| *line != "----------").skip(1) {
        if let Some((key, value)) = line.split_once(" = ") {
            if blocks.last().is_none_or(|b| b.contains_key(key)) {
                blocks.push(BTreeMap::new());
            }
            blocks.last_mut().expect("a block").insert(key, value);
        }
    }
    Ok(blocks
        .iter()
        .map(|b| SevenZEntry {
            path: b.get("Path").copied().unwrap_or_default().to_owned(),
            is_dir: b.get("Folder") == Some(&"+"),
            size: b.get("Size").and_then(|s| s.parse().ok()),
            // 7z prints the time in the zone it runs in (UTC here), seconds first.
            mtime: b.get("Modified").and_then(|m| m.get(..19)).and_then(|m| {
                jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S", m)
                    .and_then(|dt| dt.to_zoned_datetime(jiff::tz::TimeZone::UTC))
                    .map(|z| z.timestamp().as_second())
                    .ok()
            }),
            stored: b.get("Method").is_some_and(|m| m.starts_with("m0:")),
            mode: (b.get("Host OS") == Some(&"Unix"))
                .then(|| b.get("Attributes").and_then(|a| mode_of(a)))
                .flatten(),
            encrypted: b.get("Encrypted") == Some(&"+"),
        })
        .collect())
}

/// Every entry's mtime as `rar lt` (RARLAB's technical listing) prints it, in
/// archive order, read in UTC. Its exit code isn't checked: it still lists the
/// headers of an archive whose data ends early (`rar_invalid1`).
fn rar_mtimes(path: &Path, password: Option<&str>) -> Vec<Option<i64>> {
    let pw = password.map_or_else(|| "-p-".to_owned(), |p| format!("-p{p}"));
    let out = run("rar", &["lt", &pw, "--", path.to_str().expect("UTF-8 path")]);
    let text = String::from_utf8_lossy(&out.stdout);
    let mut times = Vec::new();
    for line in text.lines().map(str::trim_start) {
        if line.starts_with("Name: ") {
            times.push(None);
        } else if let (Some(time), Some(last)) = (line.strip_prefix("mtime: "), times.last_mut()) {
            // `2014-12-08 19:52:31,000000000`: whole seconds only.
            *last = time.get(..19).and_then(|t| {
                jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S", t)
                    .and_then(|dt| dt.to_zoned_datetime(jiff::tz::TimeZone::UTC))
                    .map(|z| z.timestamp().as_second())
                    .ok()
            });
        }
    }
    times
}

/// One cross-check: `None` when the oracle agrees with the golden, else what differs.
type CrossCheck = fn(&Generated) -> Option<String>;

/// What the regenerate pass learned about one fixture, for the cross-checks.
struct Generated {
    fixture: String,
    format: &'static str,
    password: Option<String>,
    multi_volume: bool,
    entries: Vec<Value>,
    lsar: Vec<Listed>,
    sevenz: Result<Vec<SevenZEntry>, String>,
    /// Entries `unar` couldn't extract, whose content came from RARLAB's `rar`.
    unar_failures: Vec<String>,
}

/// `rar p`: RARLAB's reference extractor writes one member to stdout, exiting
/// nonzero on a checksum or password failure. `-p-` never asks for a password.
fn rar_bytes(path: &Path, password: Option<&str>, entry: &str) -> Ran {
    let pw = password.map_or_else(|| "-p-".to_owned(), |p| format!("-p{p}"));
    run(
        "rar",
        &["p", "-inul", &pw, "--", path.to_str().expect("UTF-8 path"), entry],
    )
}

fn generate(fixture: &str, failures: &mut Vec<String>) -> (Value, Option<Generated>) {
    let path = fixture_path(fixture);
    let bytes = std::fs::read(&path).expect("fixture readable");
    let format = format_of(&bytes);
    let expect = expectation(fixture);
    let mut golden = Map::new();
    golden.insert("format".into(), json!(format));
    if let Some(kind) = expect.and_then(|e| e.open_error) {
        golden.insert("error".into(), json!(kind));
        return (Value::Object(golden), None);
    }
    if let Some(p) = expect.and_then(|e| e.password) {
        golden.insert("password".into(), json!(p));
    }
    // RAR uses at most 127 characters of a password and `lsar`, `unar`, and `7z`
    // don't truncate, so the tools get what RAR used. The golden keeps the full one.
    let tool_password: Option<String> = expect.and_then(|e| e.password).map(|p| p.chars().take(127).collect());
    let password = tool_password.as_deref();
    let json = lsar_json(&path, password);
    let by_7z = expect.is_some_and(|e| e.listed_by_7z);
    let volumes: Vec<String> = if by_7z {
        numbered_parts(fixture)
    } else {
        json["lsarProperties"]["XADVolumes"]
            .as_array()
            .map(|vols| {
                vols.iter()
                    .map(|v| {
                        Path::new(v.as_str().expect("volume path"))
                            .file_name()
                            .expect("name")
                            .to_string_lossy()
                            .into()
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    if volumes.len() > 1 {
        golden.insert("volumes".into(), json!(volumes));
    }
    let sevenz = sevenz_entries(&path, password);
    let listed = match (&sevenz, by_7z) {
        (Ok(sevenz), true) => listed_from_7z(sevenz),
        (Err(e), true) => panic!("{fixture}: listed by 7z, which can't: {e}"),
        (_, false) => lsar_entries(&json),
    };
    if listed.is_empty() {
        failures.push(format!(
            "{fixture}: lsar lists nothing; give it an open_error expectation"
        ));
    }
    // lsar drops RAR4's extended-time record (the odd second, for one) and 7z reads
    // it, so RAR4 times come from 7z where it lines up entry for entry, else from
    // RARLAB's own listing (p7zip 17.05 can't list some old archives).
    let rar4_times: Option<Vec<Option<i64>>> = (format == "rar4")
        .then(|| match sevenz.as_ref() {
            Ok(sz) if sz.len() == listed.len() => sz.iter().map(|e| e.mtime).collect(),
            _ => rar_mtimes(&path, password),
        })
        .filter(|times| times.len() == listed.len());
    let entry_error =
        |p: &str| expect.and_then(|e| e.entry_errors.iter().find(|(path, _)| *path == p).map(|(_, k)| *k));
    let mut entries: Vec<Value> = Vec::new();
    let mut unar_failures = Vec::new();
    for (i, item) in listed.iter().enumerate() {
        let mut entry = Map::new();
        entry.insert("path".into(), json!(item.path));
        entry.insert("is_dir".into(), json!(item.is_dir));
        entry.insert("is_symlink".into(), json!(item.symlink_target.is_some()));
        entry.insert("encrypted".into(), json!(item.encrypted));
        if !item.is_dir {
            entry.insert("size".into(), json!(item.size));
        }
        if let Some(t) = rar4_times.as_ref().and_then(|times| times[i]).or(item.mtime) {
            entry.insert("mtime".into(), json!(t));
        }
        if let Some(m) = item.mode {
            entry.insert("mode".into(), json!(m));
        }
        let error = entry_error(&item.path);
        if let Some(kind) = error {
            entry.insert("error".into(), json!(kind));
        }
        if let Some(target) = &item.symlink_target {
            let target = if target.is_empty() {
                String::from_utf8_lossy(&unar_bytes(&path, password, &item.index)).into_owned()
            } else {
                target.clone()
            };
            entry.insert("symlink_target".into(), json!(target));
        } else if let Some(target) = &item.hardlink_target {
            entry.insert("hardlink_target".into(), json!(target));
            // Served from an EARLIER regular file's bytes, or it's an error.
            let earlier = entries.iter().rev().find(|e: &&Value| {
                e["path"] == json!(target) && e["is_dir"] == json!(false) && e.get("hardlink_target").is_none()
            });
            match (earlier.and_then(|e| e.get("sha256")), error) {
                (Some(sha), None) => {
                    entry.insert("sha256".into(), sha.clone());
                }
                (None, None) => failures.push(format!(
                    "{fixture}: hardlink {} has no earlier target {target}",
                    item.path
                )),
                _ => {}
            }
        } else if error == Some("TooLarge") {
            // Cmdr refuses before doing the work, and the work is the point (2^25
            // KDF rounds per call), so the oracles skip it too.
        } else if !item.is_dir {
            // An entry listed by 7z has no lsar index to test or extract by.
            if !item.index.is_empty() && lsar_tests_ok(&path, password, &item.index) {
                entry.insert(
                    "sha256".into(),
                    json!(sha256_hex(&unar_bytes(&path, password, &item.index))),
                );
            } else {
                // `unar` 1.10.7 misreads a few valid archives; RARLAB's `rar` is the reference.
                let by_rar = rar_bytes(&path, password, &item.path);
                if by_rar.ok() {
                    unar_failures.push(item.path.clone());
                    entry.insert("sha256".into(), json!(sha256_hex(&by_rar.stdout)));
                } else if error.is_none() {
                    failures.push(format!("{fixture}: neither unar nor rar extracts {}", item.path));
                }
            }
        }
        entries.push(Value::Object(entry));
    }
    if let Some(e) = expect {
        for (p, _) in e.entry_errors {
            if !listed.iter().any(|item| item.path == *p) {
                failures.push(format!("{fixture}: expectation names {p}, which lsar doesn't list"));
            }
        }
    }
    golden.insert("entries".into(), json!(entries));
    let generated = Generated {
        fixture: fixture.to_owned(),
        format,
        password: tool_password,
        multi_volume: volumes.len() > 1,
        entries,
        lsar: listed,
        sevenz,
        unar_failures,
    };
    (Value::Object(golden), Some(generated))
}

fn is_regular(e: &Value) -> bool {
    e["is_dir"] == json!(false) && e["is_symlink"] == json!(false) && e.get("hardlink_target").is_none()
}

/// Regular entries with known content: `(path, sha256)`.
fn regular_with_sha(entries: &[Value]) -> impl Iterator<Item = (&str, &str)> {
    entries
        .iter()
        .filter(|e| is_regular(e))
        .filter_map(|e| Some((e["path"].as_str()?, e.get("sha256")?.as_str()?)))
}

/// Extracting by name is ambiguous when two entries share one.
fn unique_paths(entries: &[Value]) -> bool {
    let paths: BTreeSet<&str> = entries.iter().filter_map(|e| e["path"].as_str()).collect();
    paths.len() == entries.len()
}

/// `7z`'s view of one fixture: `None` when it agrees with lsar/unar, else what
/// differs. Homebrew's p7zip ships without its RAR codec (that code carries the
/// UnRAR license), so it lists every fixture but extracts only STORED members.
fn sevenz_gap(g: &Generated) -> Option<String> {
    let sevenz = match &g.sevenz {
        Ok(sz) => sz,
        Err(e) => return Some(e.clone()),
    };
    if sevenz.len() != g.lsar.len() {
        let theirs: Vec<&str> = sevenz.iter().map(|e| e.path.as_str()).collect();
        let ours: Vec<&str> = g.lsar.iter().map(|e| e.path.as_str()).collect();
        return Some(format!("entries differ: lsar {ours:?}, 7z {theirs:?}"));
    }
    let mut diffs = Vec::new();
    for ((ours, theirs), golden) in g.lsar.iter().zip(sevenz).zip(&g.entries) {
        let p = &ours.path;
        if *p != theirs.path {
            diffs.push(format!("path lsar {p:?}, 7z {:?}", theirs.path));
        }
        if ours.is_dir != theirs.is_dir {
            diffs.push(format!("{p}: directory flag differs"));
        }
        if is_regular(golden) && ours.size != theirs.size {
            diffs.push(format!("{p}: size lsar {:?}, 7z {:?}", ours.size, theirs.size));
        }
        // A RAR4 DOS time has two-second steps; RAR4's extended-time record adds the
        // odd second, which lsar drops and 7z keeps.
        let dropped_odd_second =
            g.format == "rar4" && matches!((ours.mtime, theirs.mtime), (Some(o), Some(t)) if t == o + 1 && o % 2 == 0);
        if ours.mtime.is_some() && theirs.mtime.is_some() && ours.mtime != theirs.mtime && !dropped_odd_second {
            diffs.push(format!("{p}: mtime lsar {:?}, 7z {:?}", ours.mtime, theirs.mtime));
        }
    }
    if unique_paths(&g.entries) {
        let path = fixture_path(&g.fixture);
        let pw = format!("-p{}", g.password.as_deref().unwrap_or("no_password"));
        let stored: BTreeSet<&str> = sevenz.iter().filter(|e| e.stored).map(|e| e.path.as_str()).collect();
        for (p, sha) in regular_with_sha(&g.entries).filter(|(p, _)| stored.contains(p)) {
            let out = run("7z", &["x", "-so", &pw, path.to_str().expect("UTF-8 path"), p]);
            if !out.ok() || sha256_hex(&out.stdout) != sha {
                diffs.push(format!("{p}: 7z x content differs (exit {:?})", out.code));
            }
        }
    }
    (!diffs.is_empty()).then(|| diffs.join("; "))
}

/// `bsdtar`'s view. libarchive decrypts no RAR and opens one volume per `-f`, so
/// encrypted and multi-volume fixtures are out of its reach by design.
fn bsdtar_gap(g: &Generated) -> Option<String> {
    if g.password.is_some() || g.multi_volume {
        return None;
    }
    let path = fixture_path(&g.fixture);
    let path = path.to_str().expect("UTF-8 path");
    let out = run("bsdtar", &["-tf", path]);
    if !out.ok() {
        return Some(format!("bsdtar -t exits {:?}", out.code));
    }
    let mut diffs = Vec::new();
    let theirs: BTreeSet<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    let ours: BTreeSet<String> = g
        .entries
        .iter()
        .filter_map(|e| e["path"].as_str().map(str::to_owned))
        .collect();
    if ours != theirs {
        diffs.push(format!("paths differ: lsar {ours:?}, bsdtar {theirs:?}"));
    }
    if unique_paths(&g.entries) {
        for (p, sha) in regular_with_sha(&g.entries) {
            let out = run("bsdtar", &["-xOf", path, p]);
            if !out.ok() || sha256_hex(&out.stdout) != sha {
                diffs.push(format!("{p}: bsdtar -x content differs (exit {:?})", out.code));
            }
        }
    }
    (!diffs.is_empty()).then(|| diffs.join("; "))
}

fn unar_gap(g: &Generated) -> Option<String> {
    (!g.unar_failures.is_empty()).then(|| format!("lsar -t fails on {:?}; rar extracts them", g.unar_failures))
}

/// RARLAB's `rar` on every member with known content (it names members by path,
/// so a fixture with a duplicated name is skipped).
fn rar_gap(g: &Generated) -> Option<String> {
    if !unique_paths(&g.entries) {
        return None;
    }
    let path = fixture_path(&g.fixture);
    let diffs: Vec<String> = regular_with_sha(&g.entries)
        .filter_map(|(p, sha)| {
            let out = rar_bytes(&path, g.password.as_deref(), p);
            (!out.ok() || sha256_hex(&out.stdout) != sha).then(|| format!("{p}: rar p differs (exit {:?})", out.code))
        })
        .collect();
    (!diffs.is_empty()).then(|| diffs.join("; "))
}

fn expected_bodies_gap(g: &Generated) -> Option<String> {
    let mut diffs = Vec::new();
    for (_, entry, file) in EXPECTED_BODIES.iter().filter(|(f, _, _)| *f == g.fixture) {
        let body = std::fs::read(fixture_path(file)).expect("expected body readable");
        let ours = g
            .entries
            .iter()
            .find(|e| e["path"] == json!(entry))
            .and_then(|e| e.get("sha256"));
        if ours != Some(&json!(sha256_hex(&body))) {
            diffs.push(format!("{entry}: unar's bytes differ from {file}"));
        }
    }
    (!diffs.is_empty()).then(|| diffs.join("; "))
}

#[test]
#[ignore = "needs lsar, unar, 7z, and bsdtar; regenerates the checked-in goldens"]
fn rar_oracle_regenerate() {
    for patch in PATCHES {
        let mut bytes = std::fs::read(fixture_path(patch.base)).expect("patch base readable");
        (patch.apply)(&mut bytes);
        std::fs::write(fixture_path(patch.output), bytes).expect("patched fixture writable");
    }
    let mut failures = Vec::new();
    let mut gaps: BTreeMap<(String, &str), String> = BTreeMap::new();
    for fixture in first_volumes() {
        let (golden, generated) = generate(&fixture, &mut failures);
        let text = super::golden::golden_text(&golden);
        std::fs::write(fixture_path(&golden_name(&fixture)), text).expect("golden writable");
        let Some(g) = generated else { continue };
        let checks: [(&str, CrossCheck); 5] = [
            ("unar", unar_gap),
            ("rar", rar_gap),
            ("7z", sevenz_gap),
            ("bsdtar", bsdtar_gap),
            ("expected bodies", expected_bodies_gap),
        ];
        for (tool, check) in checks {
            if let Some(diff) = check(&g) {
                gaps.insert((fixture.clone(), tool), diff);
            }
        }
    }
    for gap in KNOWN_GAPS {
        if gaps.remove(&(gap.fixture.to_owned(), gap.tool)).is_none() {
            failures.push(format!(
                "{} / {}: listed in KNOWN_GAPS ({}) but now agrees",
                gap.fixture, gap.tool, gap.why
            ));
        }
    }
    for ((fixture, tool), diff) in gaps {
        failures.push(format!("{fixture} / {tool}: an unlisted gap: {diff}"));
    }
    assert!(
        failures.is_empty(),
        "oracle run found {} problem(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn rar_goldens_cover_every_fixture() {
    let firsts = first_volumes();
    let wanted: BTreeSet<String> = firsts.iter().map(|f| golden_name(f)).collect();
    let present: BTreeSet<String> = cmdr_fs::dir_read::read_dir(FIXTURE_DIR)
        .expect("fixture dir exists")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".expected.json"))
        .collect();
    assert_eq!(
        wanted, present,
        "every fixture set needs exactly one golden; run rar_oracle_regenerate"
    );

    let all: BTreeSet<String> = archive_files().into_iter().collect();
    let mut covered = BTreeSet::new();
    for first in &firsts {
        let text = std::fs::read_to_string(fixture_path(&golden_name(first))).expect("golden readable");
        let golden: Value = serde_json::from_str(&text).expect("golden is JSON");
        assert!(golden["format"].is_string(), "{first}: golden has no format");
        let error = golden.get("error").and_then(Value::as_str);
        assert_ne!(
            error.is_some(),
            golden["entries"].is_array(),
            "{first}: golden needs an error XOR entries"
        );
        for kind in error.into_iter().chain(
            golden["entries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| e.get("error").and_then(Value::as_str)),
        ) {
            assert!(ERROR_KINDS.contains(&kind), "{first}: unknown error kind {kind}");
        }
        let volumes: Vec<String> = match golden["volumes"].as_array() {
            Some(vols) => vols
                .iter()
                .map(|v| v.as_str().expect("volume name").to_owned())
                .collect(),
            None => vec![first.clone()],
        };
        for volume in volumes {
            assert!(all.contains(&volume), "{first}: volume {volume} is missing");
            covered.insert(volume);
        }
    }
    let orphans: Vec<&String> = all.difference(&covered).collect();
    assert!(orphans.is_empty(), "volumes no golden claims: {orphans:?}");

    for patch in PATCHES {
        let mut bytes = std::fs::read(fixture_path(patch.base)).expect("patch base readable");
        (patch.apply)(&mut bytes);
        let checked_in = std::fs::read(fixture_path(patch.output)).expect("patched fixture checked in");
        assert!(
            bytes == checked_in,
            "{} no longer equals its recipe applied to {}",
            patch.output,
            patch.base
        );
    }
    for e in EXPECTATIONS {
        assert!(all.contains(e.fixture), "expectation for missing fixture {}", e.fixture);
    }
    for gap in KNOWN_GAPS {
        assert!(
            all.contains(gap.fixture),
            "known gap for missing fixture {}",
            gap.fixture
        );
    }
}
