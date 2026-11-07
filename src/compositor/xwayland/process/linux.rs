use std::{
    collections::BTreeSet,
    fs, io,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
};

use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken, generic::Generic};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use tracing::warn;

use super::State;

pub(super) struct ChildProcess {
    pidfd: OwnedFd,
}

impl AsFd for ChildProcess {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.pidfd.as_fd()
    }
}

impl ChildProcess {
    pub(super) fn open(pid: i32) -> io::Result<Self> {
        let pid =
            Pid::from_raw(pid).ok_or_else(|| io::Error::other("invalid XWayland child PID"))?;
        Ok(Self {
            pidfd: pidfd_open(pid, PidfdFlags::NONBLOCK)?,
        })
    }

    pub(super) fn exit_status(&self) -> io::Result<Option<i32>> {
        let status = rustix::process::waitid(
            rustix::process::WaitId::PidFd(self.pidfd.as_fd()),
            rustix::process::WaitIdOptions::EXITED
                | rustix::process::WaitIdOptions::NOWAIT
                | rustix::process::WaitIdOptions::NOHANG,
        )?;
        Ok(status.and_then(|status| status.exit_status()))
    }

    pub(super) fn signal_terminate(&self) -> io::Result<()> {
        match pidfd_send_signal(&self.pidfd, Signal::TERM) {
            Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn monitor(
        &self,
        handle: &LoopHandle<'static, State>,
        generation: u64,
    ) -> Option<RegistrationToken> {
        let fd = match self.pidfd.try_clone() {
            Ok(fd) => fd,
            Err(error) => {
                warn!(%error, "could not retain XWayland monitoring descriptor");
                return None;
            }
        };
        let process_handle = handle.clone();
        match handle.insert_source(
            Generic::new(fd, Interest::READ, Mode::Level),
            move |_, _, state| {
                state.handle_xwayland_process_exit(generation, &process_handle);
                Ok(PostAction::Remove)
            },
        ) {
            Ok(token) => Some(token),
            Err(error) => {
                warn!(%error, "could not register XWayland pidfd");
                None
            }
        }
    }
}

pub(super) fn direct_child_pids() -> io::Result<BTreeSet<i32>> {
    Ok(fs::read_to_string("/proc/thread-self/children")?
        .split_whitespace()
        .filter_map(|pid| pid.parse().ok())
        .collect())
}
