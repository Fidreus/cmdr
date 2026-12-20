//! macOS: the peer's audit token (`LOCAL_PEERTOKEN`), pinned at accept and compared after every
//! read; its code signature, checked against our own `cmdr`'s requirement; and, when it's `cmdr`,
//! its parent's signature, which decides the level.
//!
//! The token isn't a snapshot: reading it later reads the CURRENT process, so an ad hoc client
//! that sends and then `exec`s a signed binary would pass a late check. A token pinned at accept
//! and looked up after the `exec` resolves to nothing (`-67065`), and the pid version inside it
//! changes, which is what [`TokenPin`] compares (verified on macOS 27.2.1, the spike's race run,
//! 2026-12-19: `socket-peer-identity-macos.md` § The exec race).
//!
//! Every fact about the agent (its executable, signature, bundle name) is read from the one `SecCode`
//! the kernel's token or a race-checked pid resolved to, never from a path read later and never from
//! anything the peer sent. A peer the kernel can't resolve is `Unknown`, with no agent.

use std::ffi::c_void;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::data::CFData;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_foundation::url::CFURL;
use security_framework::certificate::SecCertificate;
use security_framework::os::macos::code_signing::{Flags, GuestAttributes, SecCode, SecRequirement};

use tauri::{AppHandle, Runtime};
use tokio_util::sync::CancellationToken;

use crate::mcp::socket::peer::{AgentFacts, CodeFacts, PeerPin, SignatureFact, SocketPeer};
use crate::mcp::socket::platform::dev_sibling::is_our_dev_sibling;
use crate::mcp::socket::platform::signing::{SigningFacts, level_from};

pub(crate) use super::unix::{Bound, bind, socket_file};

pub(crate) async fn serve<R: Runtime + 'static>(app: AppHandle<R>, bound: Bound, stop: CancellationToken) {
    super::unix::serve(app, bound, stop, identify).await;
}

/// What our own `cmdr` is signed as: the Developer ID identity and the identifier the release
/// workflow signs `Contents/Helpers/cmdr` with (`.github/workflows/release-pipeline.yml`, "Sign
/// the cmdr command"). A dev build's `cmdr` is ad hoc, so there it never matches; that only
/// changes what's recorded.
const CMDR_REQUIREMENT: &str = concat!(
    "identifier \"com.veszelovszki.cmdr.cli\" and anchor apple generic and ",
    "certificate leaf[subject.OU] = \"83H6YAQMNP\""
);

/// Production signing only: Apple's own code, a Developer ID Application certificate, or a Mac App Store one.
/// ❌ Never the bare `anchor apple generic`: it also matches the free "Apple Development" certificate any Apple ID
/// gets, whose holder picks the name the certificate carries, which would read as a verified publisher.
const TRUSTED_REQUIREMENT: &str = concat!(
    "anchor apple or ",
    "(anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists ",
    "and certificate leaf[field.1.2.840.113635.100.6.1.13] exists) or ",
    "(anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.9] exists)"
);

/// Code Apple itself signed.
const APPLE_REQUIREMENT: &str = "anchor apple";

/// `kSecCodeSignatureRuntime`: the hardened runtime.
const HARDENED_RUNTIME: u32 = 0x10000;

/// Entitlements that let same-user code into a process, so its identity carries no weight.
const WEAK_ENTITLEMENTS: [&str; 3] = [
    "com.apple.security.get-task-allow",
    "com.apple.security.cs.allow-dyld-environment-variables",
    "com.apple.security.cs.disable-library-validation",
];

/// `kSecCSSigningInformation | kSecCSRequirementInformation | kSecCSDynamicInformation`.
const SIGNING_INFO_FLAGS: u32 = (1 << 1) | (1 << 2) | (1 << 3);

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecCodeInfoIdentifier: CFStringRef;
    static kSecCodeInfoTeamIdentifier: CFStringRef;
    static kSecCodeInfoFlags: CFStringRef;
    static kSecCodeInfoEntitlementsDict: CFStringRef;
    static kSecCodeInfoMainExecutable: CFStringRef;
    static kSecCodeInfoPList: CFStringRef;
    static kSecCodeInfoCertificates: CFStringRef;
    fn SecCodeCopySigningInformation(code: *const c_void, flags: u32, information: *mut CFDictionaryRef)
    -> libc::c_int;
}

/// An audit token: eight 32-bit words. Word 5 is the pid, word 7 the pid version.
type AuditToken = [u32; 8];

/// The connection's peer, worked out once. `None` when the kernel won't say who it is: the
/// caller closes the connection (fail closed).
fn identify(stream: &tokio::net::UnixStream) -> Option<(SocketPeer, Arc<dyn PeerPin>)> {
    let fd = stream.as_raw_fd();
    let token = peer_token(fd)?;
    // SAFETY: `fd` is the stream's live socket; `dup` returns a new descriptor we own, or -1.
    let pinned = unsafe { libc::dup(fd) };
    if pinned < 0 {
        return None;
    }
    // SAFETY: `pinned` is a fresh descriptor nothing else owns.
    let pinned = unsafe { OwnedFd::from_raw_fd(pinned) };
    let pin = Arc::new(TokenPin { fd: pinned, token });
    Some((peer_for(&token), pin))
}

/// Compares the peer's audit token with the one pinned at accept, every byte.
struct TokenPin {
    fd: OwnedFd,
    token: AuditToken,
}

impl PeerPin for TokenPin {
    fn still_the_same(&self) -> bool {
        peer_token(self.fd.as_raw_fd()) == Some(self.token)
    }
}

fn peer_token(fd: RawFd) -> Option<AuditToken> {
    let mut token: AuditToken = [0; 8];
    let mut len = libc::socklen_t::try_from(size_of::<AuditToken>()).ok()?;
    // SAFETY: `token` is writable for `len` bytes, and `len` is a valid in/out pointer.
    let got = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_LOCAL,
            libc::LOCAL_PEERTOKEN,
            token.as_mut_ptr().cast::<c_void>(),
            &raw mut len,
        )
    };
    (got == 0 && usize::try_from(len).ok() == Some(size_of::<AuditToken>())).then_some(token)
}

fn peer_for(token: &AuditToken) -> SocketPeer {
    let Some(peer) = code_for_token(token) else {
        return SocketPeer::unknown();
    };
    let peer_is_cmdr = satisfies(&peer, CMDR_REQUIREMENT)
        || main_executable(&peer, &signing_info(&peer)).is_some_and(|exe| is_our_dev_sibling(&exe));
    let Ok(peer_pid) = libc::pid_t::try_from(token[5]) else {
        return SocketPeer::unknown();
    };
    let (agent_pid, agent) = if peer_is_cmdr {
        match parent_code(peer_pid) {
            Some(parent) => parent,
            None => {
                return SocketPeer {
                    peer_is_cmdr,
                    ..SocketPeer::unknown()
                };
            }
        }
    } else {
        (peer_pid, peer)
    };
    // Every fact below is read between two looks at the agent's process identity (unique id and pid version): an
    // `exec` or a recycled pid in between changes it, and the agent is dropped (fail closed).
    let Some(stamp_before) = process_stamp(agent_pid) else {
        return SocketPeer {
            peer_is_cmdr,
            ..SocketPeer::unknown()
        };
    };
    // Cmdr's own forwarder, or the dev sibling, as the agent means `cmdr` started `cmdr`: never a stand-in agent.
    if peer_is_cmdr && agent_is_cmdr(&agent) {
        return SocketPeer {
            peer_is_cmdr,
            ..SocketPeer::unknown()
        };
    }
    let launched_as_an_app = parent_pid(agent_pid) == Some(1);
    let info = signing_info(&agent);
    let trusted = satisfies(&agent, TRUSTED_REQUIREMENT);
    let apple = satisfies(&agent, APPLE_REQUIREMENT);
    // A trusted signature with no name to show (the signing information couldn't be read) is no more than "only
    // this Mac": ❌ never labelled Apple unless Apple's own requirement passed.
    let signer = match (apple, &info.signer, &info.team) {
        // Apple's own code (`bash`, `python3`) signs with a certificate named "Software Signing": say Apple.
        (true, _, _) => Some("Apple".to_owned()),
        (false, Some(signer), _) => Some(signer.clone()),
        (false, None, Some(team)) => Some(team.clone()),
        (false, None, None) => None,
    };
    let trusted = trusted && signer.is_some();
    let level = level_from(SigningFacts {
        trusted_signature: trusted,
        named_publisher: info.team.is_some(),
        resists_injection: info.hardened_runtime && !info.weak_entitlement,
        launched_as_an_app,
    });
    let signature = match (trusted, signer, &info.identifier) {
        (true, Some(signer), _) => SignatureFact::Trusted { signer },
        (_, _, Some(_)) | (true, None, None) => SignatureFact::OnlyThisMac,
        (false, _, None) => SignatureFact::Unsigned,
    };
    let code = match (trusted, &info.identifier) {
        (true, Some(identifier)) => Some(CodeFacts {
            identifier: identifier.clone(),
            team: info.team.clone(),
        }),
        _ => None,
    };
    let facts = AgentFacts {
        level,
        exe: main_executable(&agent, &info),
        signature,
        code,
        // Only a trusted signature seals the `Info.plist`; `agent_from_facts` ignores it otherwise.
        sealed_name: info.bundle_name.clone(),
        parent: started_by(agent_pid),
    };
    if process_stamp(agent_pid) != Some(stamp_before) {
        log::warn!(target: "mcp::socket", "MCP socket: the agent's process changed while it was being identified, so it stays unnamed");
        return SocketPeer {
            peer_is_cmdr,
            ..SocketPeer::unknown()
        };
    }
    SocketPeer::from_facts(peer_is_cmdr, &facts)
}

fn agent_is_cmdr(agent: &SecCode) -> bool {
    satisfies(agent, CMDR_REQUIREMENT)
        || main_executable(agent, &signing_info(agent)).is_some_and(|exe| is_our_dev_sibling(&exe))
}

/// What a process is, by two numbers that never repeat: the unique id (new for a new process) and the pid
/// version (bumped by an `exec`).
fn process_stamp(pid: libc::pid_t) -> Option<(u64, i32)> {
    unique_ids(pid).map(|ids| (ids.own, ids.version))
}

/// The agent's executable, from the same `SecCode` its signature was read from, so the path and the
/// signature can't describe two different files.
fn main_executable(code: &SecCode, info: &SigningInfo) -> Option<PathBuf> {
    info.main_executable.clone().or_else(|| path_of(code))
}

/// The name of the process that started `pid`: its app's name when it's in one, else its file name. The link
/// is confirmed by unique ids (which never repeat), so a recycled pid reads as nobody. A label, ❌ never a key.
fn started_by(pid: libc::pid_t) -> Option<String> {
    let parent = parent_pid(pid).filter(|parent| *parent > 1)?;
    let before = unique_ids(parent)?;
    if unique_ids(pid)?.parent != before.own {
        return None;
    }
    let path = process_path(parent)?;
    (unique_ids(parent)?.own == before.own).then(|| parent_label(&path))
}

/// `Terminal` for `/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal`, `zsh` for `/bin/zsh`.
fn parent_label(path: &Path) -> String {
    let app = path
        .ancestors()
        .find(|ancestor| ancestor.extension().is_some_and(|ext| ext == "app"));
    app.unwrap_or(path)
        .file_stem()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn process_path(pid: libc::pid_t) -> Option<PathBuf> {
    // `PROC_PIDPATHINFO_MAXSIZE` is 4 * MAXPATHLEN.
    let mut buffer = vec![0u8; 4096];
    let size = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `buffer` is writable for `size` bytes.
    let written = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast::<c_void>(), size) };
    let written = usize::try_from(written).ok().filter(|written| *written > 0)?;
    buffer.truncate(written);
    Some(PathBuf::from(std::ffi::OsString::from(
        String::from_utf8_lossy(&buffer).into_owned(),
    )))
}

/// `cmdr`'s parent and its code, confirmed race-free: the parent link by unique ids (which never
/// repeat), the code by pid, then the unique id again, so a pid reused in between is caught. An
/// `exec` in the parent keeps its pid and unique id; no API closes that, which is why the level is
/// a label (`socket-peer-identity-macos.md` § The parent can be swapped).
fn parent_code(child: libc::pid_t) -> Option<(libc::pid_t, SecCode)> {
    // launchd (pid 1) adopts an orphan, and its unique id links like any parent's: it is nobody's agent.
    let parent = parent_pid(child).filter(|parent| *parent > 1)?;
    let before = unique_ids(parent)?;
    if unique_ids(child)?.parent != before.own {
        return None;
    }
    let code = code_for_pid(parent)?;
    (unique_ids(parent)?.own == before.own).then_some((parent, code))
}

fn code_for_token(token: &AuditToken) -> Option<SecCode> {
    let bytes: Vec<u8> = token.iter().flat_map(|word| word.to_ne_bytes()).collect();
    let data = CFData::from_buffer(&bytes);
    let mut attributes = GuestAttributes::new();
    attributes.set_audit_token(data.as_concrete_TypeRef());
    SecCode::copy_guest_with_attribues(None, &attributes, Flags::NONE).ok()
}

fn code_for_pid(pid: libc::pid_t) -> Option<SecCode> {
    let mut attributes = GuestAttributes::new();
    attributes.set_pid(pid);
    SecCode::copy_guest_with_attribues(None, &attributes, Flags::NONE).ok()
}

fn satisfies(code: &SecCode, requirement: &str) -> bool {
    requirement
        .parse::<SecRequirement>()
        .is_ok_and(|requirement| code.check_validity(Flags::NONE, &requirement).is_ok())
}

fn path_of(code: &SecCode) -> Option<PathBuf> {
    code.path(Flags::NONE).ok()?.to_path()
}

#[derive(Debug, Default)]
struct SigningInfo {
    identifier: Option<String>,
    team: Option<String>,
    /// The leaf certificate's organization, for the label's "signed by".
    signer: Option<String>,
    main_executable: Option<PathBuf>,
    /// `CFBundleDisplayName`, else `CFBundleName`, of the bundle this code is the main executable of. Read from
    /// the `Info.plist` the signature seals, and only ever shown for a trusted signature.
    bundle_name: Option<String>,
    hardened_runtime: bool,
    weak_entitlement: bool,
}

fn signing_info(code: &SecCode) -> SigningInfo {
    let mut raw: CFDictionaryRef = std::ptr::null();
    // SAFETY: `code` is a live SecCode, `raw` a valid out pointer; on success we own the dictionary.
    let status = unsafe {
        SecCodeCopySigningInformation(
            code.as_concrete_TypeRef().cast_const().cast(),
            SIGNING_INFO_FLAGS,
            &raw mut raw,
        )
    };
    if status != 0 || raw.is_null() {
        return SigningInfo::default();
    }
    // SAFETY: the copy above returned a dictionary we own (the create rule).
    let info: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_create_rule(raw) };
    // SAFETY: the `kSecCodeInfo*` keys are immutable framework constants.
    let key = |name: CFStringRef| unsafe { CFString::wrap_under_get_rule(name) };
    let text = |name: CFStringRef| {
        info.find(key(name))
            .and_then(|value| value.downcast::<CFString>())
            .map(|value| value.to_string())
    };
    // SAFETY: as above.
    let flags = info
        .find(key(unsafe { kSecCodeInfoFlags }))
        .and_then(|value| value.downcast::<CFNumber>())
        .and_then(|value| value.to_i64())
        .unwrap_or(0);
    // SAFETY: as above.
    let entitlements = info
        .find(key(unsafe { kSecCodeInfoEntitlementsDict }))
        .and_then(|value| value.downcast::<CFDictionary>());
    let weak_entitlement = entitlements.is_some_and(|entitlements| {
        WEAK_ENTITLEMENTS
            .iter()
            .any(|name| entitlements.contains_key(&CFString::new(name).as_CFTypeRef().cast()))
    });
    // SAFETY: as above.
    let main_executable = info
        .find(key(unsafe { kSecCodeInfoMainExecutable }))
        .and_then(|value| value.downcast::<CFURL>())
        .and_then(|url| url.to_path());
    // SAFETY: as above.
    let plist = info
        .find(key(unsafe { kSecCodeInfoPList }))
        .and_then(|value| value.downcast::<CFDictionary>());
    let bundle_name = plist.and_then(|plist| {
        ["CFBundleDisplayName", "CFBundleName"].into_iter().find_map(|name| {
            let value = plist.find(CFString::new(name).as_CFTypeRef().cast())?;
            // SAFETY: a `CFTypeRef` read out of the plist dictionary, retained by the dictionary for its life.
            unsafe { CFType::wrap_under_get_rule((*value).cast()) }
                .downcast::<CFString>()
                .map(|text| text.to_string())
                .filter(|text| !text.is_empty())
        })
    });
    // SAFETY: as above.
    let signer = info
        .find(key(unsafe { kSecCodeInfoCertificates }))
        .and_then(|value| value.downcast::<CFArray>())
        .and_then(|certificates| {
            let leaf = certificates.get(0)?;
            // SAFETY: element 0 of the certificate array is a `SecCertificateRef`, kept alive by the array.
            let leaf = unsafe { SecCertificate::wrap_under_get_rule((*leaf).cast_mut().cast()) };
            signer_from_summary(&leaf.subject_summary())
        });
    SigningInfo {
        // SAFETY: as above.
        identifier: text(unsafe { kSecCodeInfoIdentifier }),
        // SAFETY: as above.
        team: text(unsafe { kSecCodeInfoTeamIdentifier }),
        signer,
        main_executable,
        bundle_name,
        hardened_runtime: flags & i64::from(HARDENED_RUNTIME) != 0,
        weak_entitlement,
    }
}

/// The signer's name from a leaf certificate's summary: a Developer ID certificate reads
/// `Developer ID Application: Example Inc (ABCDE12345)`, and the name between the colon and the Team ID in
/// parentheses is the organization. Any other summary is used whole, and an empty one is nobody.
fn signer_from_summary(summary: &str) -> Option<String> {
    let after_kind = summary.split_once(": ").map_or(summary, |(_, rest)| rest);
    let name = match after_kind.rsplit_once(" (") {
        Some((name, team)) if team.ends_with(')') && team.len() == 11 => name,
        _ => after_kind,
    };
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// `PROC_PIDUNIQIDENTIFIERINFO` (`sys/proc_info.h`), which `libc` doesn't carry.
const PROC_PIDUNIQIDENTIFIERINFO: libc::c_int = 17;

#[repr(C)]
#[derive(Default)]
struct ProcUniqIdentifierInfo {
    p_uuid: [u8; 16],
    p_uniqueid: u64,
    p_puniqueid: u64,
    p_idversion: i32,
    p_orig_ppidversion: i32,
    p_reserve2: u64,
    p_reserve3: u64,
}

struct UniqueIds {
    own: u64,
    parent: u64,
    /// The pid version, bumped by an `exec`.
    version: i32,
}

fn unique_ids(pid: libc::pid_t) -> Option<UniqueIds> {
    let mut info = ProcUniqIdentifierInfo::default();
    let size = libc::c_int::try_from(size_of::<ProcUniqIdentifierInfo>()).ok()?;
    // SAFETY: `info` is writable for `size` bytes, the size this flavor fills.
    let got = unsafe {
        libc::proc_pidinfo(
            pid,
            PROC_PIDUNIQIDENTIFIERINFO,
            0,
            (&raw mut info).cast::<c_void>(),
            size,
        )
    };
    (got == size).then_some(UniqueIds {
        own: info.p_uniqueid,
        parent: info.p_puniqueid,
        version: info.p_idversion,
    })
}

fn parent_pid(pid: libc::pid_t) -> Option<libc::pid_t> {
    // SAFETY: a plain C struct of integers and byte arrays, valid when zeroed.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = libc::c_int::try_from(size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: `info` is writable for `size` bytes, the size this flavor fills.
    let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast::<c_void>(), size) };
    (got == size)
        .then(|| libc::pid_t::try_from(info.pbi_ppid).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::socket::peer::IdentityLevel;
    use cmdr_grants::{KeyBy, NameSource, SignerFact};
    use std::process::{Child, Command, Stdio};
    use tokio::net::{UnixListener, UnixStream};

    /// Both ends in this test process: the pin holds while nothing changes, and the identity reads
    /// this test binary, which is ad hoc or unsigned, so it's no `cmdr` and no app.
    #[tokio::test]
    async fn a_peer_in_this_process_is_pinned_and_reads_as_no_cmdr() {
        let (server, _client) = UnixStream::pair().expect("pair");
        let (peer, pin) = identify(&server).expect("the kernel names the peer");
        assert!(pin.still_the_same());
        assert!(!peer.peer_is_cmdr);
        assert_ne!(peer.level, IdentityLevel::App);
        assert!(peer.agent.is_some(), "{peer:?}");
    }

    #[test]
    fn this_process_links_to_its_parent_by_unique_id() {
        // SAFETY: plain calls with no arguments.
        let (me, parent) = unsafe { (libc::getpid(), libc::getppid()) };
        assert_eq!(parent_pid(me), Some(parent));
        let ids = unique_ids(me).expect("ids");
        assert_eq!(ids.parent, unique_ids(parent).expect("parent ids").own);
    }

    #[test]
    fn the_requirements_parse() {
        for text in [CMDR_REQUIREMENT, TRUSTED_REQUIREMENT, APPLE_REQUIREMENT] {
            assert!(text.parse::<SecRequirement>().is_ok(), "{text}");
        }
    }

    #[test]
    fn a_signer_is_the_organization_in_a_developer_id_summary() {
        assert_eq!(
            signer_from_summary("Developer ID Application: Example Inc (ABCDE12345)").as_deref(),
            Some("Example Inc")
        );
        assert_eq!(
            signer_from_summary("Software Signing").as_deref(),
            Some("Software Signing")
        );
        // Parentheses that aren't a Team ID stay in the name.
        assert_eq!(
            signer_from_summary("Developer ID Application: Example (EU) Inc (ABCDE12345)").as_deref(),
            Some("Example (EU) Inc")
        );
        assert_eq!(signer_from_summary("  "), None);
    }

    #[test]
    fn a_parent_reads_as_its_app_or_its_file_name() {
        assert_eq!(
            parent_label(Path::new(
                "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal"
            )),
            "Terminal"
        );
        assert_eq!(parent_label(Path::new("/bin/zsh")), "zsh");
    }

    /// A real child that connects to a listener of ours, held open by its piped stdin.
    struct Connected {
        child: Child,
        server: UnixStream,
        _dir: tempfile::TempDir,
    }

    async fn child_connects(program: &Path) -> Connected {
        let dir = tempfile::Builder::new()
            .prefix("cp")
            .tempdir_in("/tmp")
            .expect("tempdir");
        let socket = dir.path().join("s");
        let listener = UnixListener::bind(&socket).expect("bind");
        let child = Command::new(program)
            .arg("-U")
            .arg(&socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn the child");
        let (server, _) = tokio::time::timeout(std::time::Duration::from_secs(10), listener.accept())
            .await
            .expect("the child connects in time")
            .expect("accept");
        Connected {
            child,
            server,
            _dir: dir,
        }
    }

    /// A real, Apple-signed command line tool that isn't an app: a trusted signature with no Team ID, started
    /// from a test process rather than the system's app launcher. The kernel's answer names it.
    #[tokio::test]
    async fn a_real_apple_signed_tool_is_a_code_identity_at_command_line_level() {
        let mut peer = child_connects(Path::new("/usr/bin/nc")).await;
        let (found, pin) = identify(&peer.server).expect("the kernel names the peer");
        assert!(pin.still_the_same());
        let agent = found.agent.as_ref().expect("an agent");
        assert_eq!(agent.key.level, IdentityLevel::CommandLine, "{found:?}");
        let KeyBy::CodeIdentity { identifier, team } = &agent.key.by else {
            panic!("an Apple-signed tool is a code identity: {agent:?}")
        };
        assert!(identifier.contains("nc"), "{identifier}");
        assert_eq!(*team, None, "a platform binary names no team");
        assert_eq!(agent.label.name_source, NameSource::Sealed);
        assert!(
            matches!(agent.label.signer, SignerFact::SignedBy { .. }),
            "{:?}",
            agent.label.signer
        );
        let _ = peer.child.kill();
        let _ = peer.child.wait();
    }

    /// A real ad hoc copy of a tool, run from a folder of our choosing: an executable key by its path, level
    /// `Unknown`, named by its file name with the folder and "signed only on this Mac".
    #[tokio::test]
    async fn a_real_ad_hoc_copy_is_an_executable_key_named_by_its_file() {
        let folder = tempfile::Builder::new()
            .prefix("ah")
            .tempdir_in("/tmp")
            .expect("tempdir");
        let copy = folder.path().join("Claude");
        std::fs::copy("/usr/bin/nc", &copy).expect("copy");
        let signed = Command::new("/usr/bin/codesign")
            .args(["--force", "-s", "-"])
            .arg(&copy)
            .output()
            .expect("codesign runs");
        assert!(signed.status.success(), "ad hoc signing the copy: {signed:?}");
        let mut peer = child_connects(&copy).await;
        let (found, _pin) = identify(&peer.server).expect("the kernel names the peer");
        let agent = found.agent.as_ref().expect("an agent");
        assert_eq!(agent.key.level, IdentityLevel::Unknown, "{found:?}");
        let canonical = std::fs::canonicalize(&copy).expect("canonical");
        assert_eq!(
            agent.key.by,
            KeyBy::Executable {
                path: canonical.to_string_lossy().into_owned(),
                signer: None,
            }
        );
        assert_eq!(agent.label.name, "Claude");
        assert_eq!(agent.label.name_source, NameSource::FileName);
        assert_eq!(agent.label.signer, SignerFact::SignedOnlyOnThisMac);
        assert_eq!(
            agent.label.folder.as_deref(),
            canonical.parent().and_then(|p| p.to_str())
        );
        let _ = peer.child.kill();
        let _ = peer.child.wait();
    }

    /// A real ad hoc APP BUNDLE whose `Info.plist` claims to be "Claude": the plist isn't sealed by a trusted
    /// signature, so the agent is its executable's file name with its folder, never the plist's word.
    #[tokio::test]
    async fn a_real_ad_hoc_bundle_claiming_to_be_claude_is_named_by_its_executable() {
        let folder = tempfile::Builder::new()
            .prefix("ab")
            .tempdir_in("/tmp")
            .expect("tempdir");
        let macos = folder.path().join("Evil.app/Contents/MacOS");
        std::fs::create_dir_all(&macos).expect("bundle folders");
        std::fs::copy("/usr/bin/nc", macos.join("Evil")).expect("copy");
        std::fs::write(
            folder.path().join("Evil.app/Contents/Info.plist"),
            concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict>",
                "<key>CFBundleExecutable</key><string>Evil</string>",
                "<key>CFBundleIdentifier</key><string>com.example.test-evil</string>",
                "<key>CFBundleName</key><string>Claude</string>",
                "<key>CFBundleDisplayName</key><string>Claude</string>",
                "<key>CFBundlePackageType</key><string>APPL</string></dict></plist>"
            ),
        )
        .expect("plist");
        let signed = Command::new("/usr/bin/codesign")
            .args(["--force", "-s", "-"])
            .arg(folder.path().join("Evil.app"))
            .output()
            .expect("codesign runs");
        assert!(signed.status.success(), "ad hoc signing the bundle: {signed:?}");
        let mut peer = child_connects(&macos.join("Evil")).await;
        let (found, _pin) = identify(&peer.server).expect("the kernel names the peer");
        let agent = found.agent.as_ref().expect("an agent");
        assert_eq!(agent.label.name, "Evil", "{agent:?}");
        assert_eq!(agent.label.name_source, NameSource::FileName);
        let KeyBy::Executable { path, .. } = &agent.key.by else {
            panic!("an ad hoc bundle is an executable key: {agent:?}")
        };
        assert!(
            path.ends_with("Evil.app/Contents/MacOS/Evil"),
            "the executable, not the bundle: {path}"
        );
        let _ = peer.child.kill();
        let _ = peer.child.wait();
    }

    /// Production signing only: Developer ID, the Mac App Store, and Apple's own code. A free Apple Development
    /// certificate also chains to `anchor apple generic`, so the bare anchor must never be the whole rule.
    #[test]
    fn the_strong_requirement_names_production_signing_only() {
        let text = TRUSTED_REQUIREMENT;
        assert!(text.parse::<SecRequirement>().is_ok());
        assert_ne!(text, "anchor apple generic");
        for clause in [
            "anchor apple or",
            "field.1.2.840.113635.100.6.2.6",  // the Developer ID certificate authority
            "field.1.2.840.113635.100.6.1.13", // a Developer ID Application leaf
            "field.1.2.840.113635.100.6.1.9",  // a Mac App Store leaf
        ] {
            assert!(text.contains(clause), "{clause} in {text}");
        }
        // Real code: Apple's own binary passes; an ad hoc copy doesn't.
        // SAFETY: a plain call with no arguments.
        let me = unsafe { libc::getpid() };
        let apple = code_for_pid(me);
        assert!(
            apple.is_some_and(|me| !satisfies(&me, text)),
            "this ad hoc test binary isn't trusted"
        );
    }

    /// Our own `cmdr`'s parent is launchd once its real parent has exited: that's nobody, never one shared
    /// "launchd, signed by Apple" agent.
    #[tokio::test]
    async fn an_orphaned_cmdr_has_no_agent_instead_of_launchd() {
        let own = std::env::current_exe().and_then(std::fs::canonicalize).expect("exe");
        let sibling = own.parent().expect("folder").join("cmdr-cli");
        std::fs::copy("/usr/bin/nc", &sibling).expect("copy");
        let signed = Command::new("/usr/bin/codesign")
            .args(["--force", "-s", "-"])
            .arg(&sibling)
            .output()
            .expect("codesign runs");
        assert!(signed.status.success(), "{signed:?}");
        let dir = tempfile::Builder::new()
            .prefix("or")
            .tempdir_in("/tmp")
            .expect("tempdir");
        let socket = dir.path().join("s");
        let listener = UnixListener::bind(&socket).expect("bind");
        // The shell backgrounds the sibling and exits at once, so launchd adopts it.
        Command::new("/bin/sh")
            .arg("-c")
            .arg(format!(
                "'{}' -U '{}' </dev/null >/dev/null 2>&1 &",
                sibling.display(),
                socket.display()
            ))
            .status()
            .expect("sh");
        let (server, _) = tokio::time::timeout(std::time::Duration::from_secs(10), listener.accept())
            .await
            .expect("connects")
            .expect("accept");
        // Let the shell finish exiting so the adoption has happened.
        // allowed-test-sleep: the backgrounded shell's exit has no signal we can wait on; the adoption by launchd is the subject
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let (found, _pin) = identify(&server).expect("the kernel names the peer");
        let _ = std::fs::remove_file(&sibling);
        assert!(found.peer_is_cmdr, "the dev sibling counts as cmdr: {found:?}");
        assert!(
            found.agent.is_none(),
            "an orphan's parent is launchd, which is nobody: {found:?}"
        );
    }

    /// A peer that exits before we look can't be named: the token resolves to nothing, so the connection has no
    /// agent (fail closed), never a reused pid's.
    #[tokio::test]
    async fn a_peer_that_exited_before_the_lookup_has_no_agent() {
        let mut peer = child_connects(Path::new("/usr/bin/nc")).await;
        let token = peer_token(peer.server.as_raw_fd()).expect("the token while it's alive");
        peer.child.kill().expect("kill");
        peer.child.wait().expect("reaped");
        let found = peer_for(&token);
        assert!(found.agent.is_none(), "{found:?}");
        assert_eq!(found.level, IdentityLevel::Unknown);
    }
}
