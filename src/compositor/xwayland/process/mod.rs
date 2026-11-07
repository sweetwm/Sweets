use std::{
    collections::BTreeSet,
    io,
    os::fd::AsFd,
    time::{Duration, Instant},
};

use calloop::{LoopHandle, RegistrationToken};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use smithay::reexports::wayland_server::{Client, DisplayHandle};
use tracing::{info, warn};

use super::State;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "freebsd")]
mod freebsd;
#[cfg(target_os = "freebsd")]
use freebsd as platform;

pub(super) struct ChildProcess(platform::ChildProcess);

pub(super) fn direct_child_pids() -> io::Result<BTreeSet<i32>> {
    platform::direct_child_pids()
}

impl ChildProcess {
    pub(super) fn open(pid: i32) -> io::Result<Self> {
        platform::ChildProcess::open(pid).map(Self)
    }

    pub(super) fn monitor(
        &self,
        handle: &LoopHandle<'static, State>,
        generation: u64,
    ) -> Option<RegistrationToken> {
        self.0.monitor(handle, generation)
    }

    /// Stops the owned child after normal event dispatch has ended.
    pub(super) fn terminate(&self, client: &Client, display: &DisplayHandle) -> io::Result<()> {
        if client.get_credentials(display).is_err() {
            return Ok(());
        }
        // Smithay cannot reap this owned child until its live Wayland client disconnects.
        self.0.signal_terminate()?;
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let timeout = PollTimeout::try_from(remaining).map_err(io::Error::other)?;
            let mut descriptors = [PollFd::new(self.0.as_fd(), PollFlags::POLLIN)];
            match poll(&mut descriptors, timeout) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "XWayland did not terminate",
                    ));
                }
                Ok(_)
                    if descriptors[0]
                        .revents()
                        .is_some_and(|flags| flags.contains(PollFlags::POLLIN)) =>
                {
                    match self.0.exit_status()? {
                        Some(0) => {
                            info!("XWayland child exited cleanly");
                            return Ok(());
                        }
                        status => {
                            return Err(io::Error::other(format!(
                                "XWayland exited abnormally: {status:?}"
                            )));
                        }
                    }
                }
                Ok(_) => return Err(io::Error::other("invalid XWayland exit notification")),
                Err(nix::errno::Errno::EINTR) if Instant::now() < deadline => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
}

pub(super) fn capture(
    before: &BTreeSet<i32>,
    handle: &LoopHandle<'static, State>,
    generation: u64,
) -> (Option<ChildProcess>, Option<RegistrationToken>) {
    let child = direct_child_pids().and_then(|after| {
        let mut new = after.difference(before);
        let pid = new
            .next()
            .copied()
            .filter(|_| new.next().is_none())
            .ok_or_else(|| io::Error::other("could not identify the one XWayland child"))?;
        ChildProcess::open(pid)
    });
    match child {
        Ok(child) => {
            let token = child.monitor(handle, generation);
            (Some(child), token)
        }
        Err(error) => {
            warn!(%error, generation, "could not retain the XWayland child");
            (None, None)
        }
    }
}
