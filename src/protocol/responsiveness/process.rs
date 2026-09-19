use std::os::{
    fd::{AsFd, OwnedFd},
    unix::net::UnixStream,
};

use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::socket::{
    getsockopt,
    sockopt::{PeerCredentials, PeerPidfd},
};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use tracing::debug;

/// the process that connected one Wayland client, held as a pidfd, a
/// signal can only ever reach that process, never a reused pid
#[derive(Debug)]
pub(crate) struct ClientProcess {
    pidfd: OwnedFd,
    pid: i32,
}

impl ClientProcess {
    /// reads the peer of a freshly accepted client socket
    pub(crate) fn from_stream(stream: &UnixStream) -> Option<Self> {
        let pid = match getsockopt(stream, PeerCredentials) {
            Ok(credentials) => credentials.pid(),
            Err(error) => {
                debug!(%error, "could not read the Wayland client's credentials");
                return None;
            }
        };
        // SO_PEERPIDFD names the process that connected even if it has since
        // exited, and it needs Linux 6.5. Before that, pidfd_open right after
        // accept is the closest equivalent
        let pidfd = getsockopt(stream, PeerPidfd).or_else(|_| {
            let raw = Pid::from_raw(pid).ok_or(nix::errno::Errno::ESRCH)?;
            pidfd_open(raw, PidfdFlags::empty())
                .map_err(|error| nix::errno::Errno::from_raw(error.raw_os_error()))
        });
        match pidfd {
            Ok(pidfd) => Some(Self { pidfd, pid }),
            Err(error) => {
                debug!(%error, pid, "could not open a pidfd for the Wayland client");
                None
            }
        }
    }

    pub(crate) fn pid(&self) -> i32 {
        self.pid
    }

    /// the executable the process runs or None when it cannot be read
    pub(crate) fn executable(&self) -> Option<String> {
        let path = std::fs::read_link(format!("/proc/{}/exe", self.pid)).ok()?;
        if self.has_exited() {
            return None;
        }
        path.into_os_string().into_string().ok()
    }

    /// a pidfd polls readable once its process has exited
    fn has_exited(&self) -> bool {
        let mut fds = [PollFd::new(self.pidfd.as_fd(), PollFlags::POLLIN)];
        // an error cannot prove the process alive, so it counts as exited
        poll(&mut fds, PollTimeout::ZERO).map_or(true, |ready| ready > 0)
    }

    pub(crate) fn is_compositor(&self) -> bool {
        self.pid == std::process::id().cast_signed()
    }

    pub(crate) fn signal(&self, signal: ProcessSignal) -> rustix::io::Result<()> {
        pidfd_send_signal(self.pidfd.as_fd(), signal.into())
    }

    pub(crate) fn try_clone(&self) -> std::io::Result<Self> {
        Ok(Self {
            pidfd: self.pidfd.try_clone()?,
            pid: self.pid,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProcessSignal {
    Terminate,
    Kill,
}

impl ProcessSignal {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Terminate => "SIGTERM",
            Self::Kill => "SIGKILL",
        }
    }
}

impl From<ProcessSignal> for Signal {
    fn from(signal: ProcessSignal) -> Self {
        match signal {
            ProcessSignal::Terminate => Self::TERM,
            ProcessSignal::Kill => Self::KILL,
        }
    }
}
