//! Linux: `SO_PEERCRED`'s pid, a pidfd (`SO_PEERPIDFD`, kernel 6.5+) so a reused pid can't stand
//! in for an exited peer, and `/proc/<pid>/exe`. No code signatures exist, so the level is
//! `CommandLine` at best, and nothing closes connect-fork-exec (there's no exec generation to
//! compare): the pin catches a peer that's gone or now runs a different executable
//! (`socket-peer-identity-windows-linux.md` § Linux).

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, Runtime};
use tokio_util::sync::CancellationToken;

use crate::mcp::socket::peer::{AgentFacts, IdentityLevel, PeerPin, SignatureFact, SocketPeer};

pub(crate) use super::unix::{Bound, bind, socket_file};

pub(crate) async fn serve<R: Runtime + 'static>(app: AppHandle<R>, bound: Bound, stop: CancellationToken) {
    super::unix::serve(app, bound, stop, identify).await;
}

/// Our own forwarder, by name: Linux can't prove it, so `cmdr`'s parent is taken as the agent.
fn named_like_cmdr(path: &std::path::Path) -> bool {
    let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
    stem == "cmdr" || stem == "cmdr-cli"
}

/// `SO_PEERPIDFD` (`asm-generic/socket.h`), which `libc` doesn't export at the top level.
const SO_PEERPIDFD: libc::c_int = 77;

fn identify(stream: &tokio::net::UnixStream) -> Option<(SocketPeer, Arc<dyn PeerPin>)> {
    let pid = stream.peer_cred().ok()?.pid()?;
    let pidfd = peer_pidfd(stream.as_raw_fd());
    let exe = exe_of(pid)?;
    let pin = Arc::new(ProcessPin {
        pid,
        pidfd,
        exe: exe.clone(),
    });
    if !pin.still_the_same() {
        return None;
    }
    let peer_is_cmdr = named_like_cmdr(&exe);
    let agent = match peer_is_cmdr {
        true => parent_of_older(pid).and_then(|parent| exe_of(parent).map(|exe| (parent, exe))),
        false => Some((pid, exe)),
    };
    let peer = match agent {
        // Linux has no code signatures: every peer is a command line at best, and the executable is all there is.
        Some((agent_pid, agent_exe)) => SocketPeer::from_facts(
            false,
            &AgentFacts {
                level: IdentityLevel::CommandLine,
                exe: Some(agent_exe),
                signature: SignatureFact::Unsigned,
                code: None,
                sealed_name: None,
                parent: started_by(agent_pid),
            },
        ),
        // `cmdr`'s parent is gone, younger than it, or unreadable (re-parented to init, say).
        None => SocketPeer::unknown(),
    };
    Some((peer, pin))
}

/// The name of the process that started `pid`, a label: its executable's file name.
fn started_by(pid: libc::pid_t) -> Option<String> {
    let parent = parent_of_older(pid)?;
    exe_of(parent)?
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

/// `pid`'s parent, only when it's a real process that started before `pid`: a re-parent to init
/// reads as nobody, and so does a recycled pid younger than its child. A subreaper (`systemd --user`) can't be told
/// from a real parent: an orphan under one reads as the subreaper's executable, a shared weak agent. No kernel
/// signal separates them; the key is `Executable` (weak), so it borrows nothing a weak agent doesn't start with.
fn parent_of_older(pid: libc::pid_t) -> Option<libc::pid_t> {
    let parent = parent_of(pid).filter(|parent| *parent > 1)?;
    let child_started = start_time_of(pid)?;
    (start_time_of(parent)? <= child_started).then_some(parent)
}

fn start_time_of(pid: libc::pid_t) -> Option<u64> {
    start_time_from_stat(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// Field 22 of `/proc/<pid>/stat`, in clock ticks since boot; read past the name's closing paren.
fn start_time_from_stat(stat: &str) -> Option<u64> {
    let after_name = &stat[stat.rfind(')')? + 1..];
    // The first field after the name is field 3 (the state), so field 22 is the 20th.
    after_name.split_whitespace().nth(19)?.parse().ok()
}

struct ProcessPin {
    pid: libc::pid_t,
    pidfd: Option<OwnedFd>,
    exe: PathBuf,
}

impl PeerPin for ProcessPin {
    fn still_the_same(&self) -> bool {
        let alive = self.pidfd.as_ref().is_none_or(|pidfd| !has_exited(pidfd));
        alive && exe_of(self.pid).as_ref() == Some(&self.exe)
    }
}

fn peer_pidfd(socket: libc::c_int) -> Option<OwnedFd> {
    let mut fd: libc::c_int = -1;
    let mut len = libc::socklen_t::try_from(size_of::<libc::c_int>()).ok()?;
    // SAFETY: `fd` is writable for `len` bytes; `len` is a valid in/out pointer.
    let got = unsafe {
        libc::getsockopt(
            socket,
            libc::SOL_SOCKET,
            SO_PEERPIDFD,
            (&raw mut fd).cast(),
            &raw mut len,
        )
    };
    // SAFETY: on success the kernel handed us a new pidfd nothing else owns.
    (got == 0 && fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

/// A pidfd polls readable once its process has exited.
fn has_exited(pidfd: &OwnedFd) -> bool {
    let mut poll = libc::pollfd {
        fd: pidfd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid `pollfd`, a zero timeout.
    let ready = unsafe { libc::poll(&raw mut poll, 1, 0) };
    ready != 0
}

fn exe_of(pid: libc::pid_t) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// The fourth field of `/proc/<pid>/stat`, read after the command name's closing paren (a name may
/// hold spaces and parens).
fn parent_of(pid: libc::pid_t) -> Option<libc::pid_t> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parent_from_stat(&stat)
}

fn parent_from_stat(stat: &str) -> Option<libc::pid_t> {
    let after_name = &stat[stat.rfind(')')? + 1..];
    after_name.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parent_is_read_past_a_name_with_spaces_and_parens() {
        assert_eq!(parent_from_stat("4242 (my (odd) name) S 17 4242 4242 0 -1"), Some(17));
        assert_eq!(parent_from_stat("garbage"), None);
    }

    #[test]
    fn the_start_time_is_read_past_a_name_with_spaces_and_parens() {
        let stat = "4242 (my (odd) name) S 17 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 987654 1000 100";
        assert_eq!(start_time_from_stat(stat), Some(987_654));
        assert_eq!(start_time_from_stat("garbage"), None);
    }

    #[tokio::test]
    async fn a_peer_in_this_process_is_pinned_and_labelled() {
        let (server, _client) = tokio::net::UnixStream::pair().expect("pair");
        let (peer, pin) = identify(&server).expect("the kernel names the peer");
        assert!(pin.still_the_same());
        assert_eq!(peer.level, IdentityLevel::CommandLine);
        assert!(peer.agent.is_some());
    }

    /// A real process the pin follows: once it's gone, the pin stops holding (no reused pid stands in).
    #[test]
    fn a_real_process_that_exits_fails_the_pin() {
        let mut child = std::process::Command::new("sleep").arg("30").spawn().expect("spawn");
        let pid = i32::try_from(child.id()).expect("pid");
        let pin = ProcessPin {
            pid,
            pidfd: None,
            exe: exe_of(pid).expect("exe"),
        };
        assert!(pin.still_the_same());
        child.kill().expect("kill");
        child.wait().expect("reaped");
        assert!(!pin.still_the_same(), "a gone process is no longer the peer");
    }
}
