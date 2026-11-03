use std::{io, os::unix::net::UnixStream};

use super::ProcessSignal;

/// FreeBSD cannot acquire a process descriptor for an arbitrary connecting client
#[derive(Debug)]
pub(crate) struct ClientProcess {
    pid: i32,
}

impl ClientProcess {
    pub(crate) fn from_stream(_stream: &UnixStream) -> Option<Self> {
        tracing::debug!("client process identity unavailable; refusing process-based authority");
        None
    }

    pub(crate) fn pid(&self) -> i32 {
        self.pid
    }

    pub(crate) fn executable(&self) -> Option<String> {
        None
    }

    pub(crate) fn is_compositor(&self) -> bool {
        self.pid == std::process::id().cast_signed()
    }

    pub(crate) fn signal(&self, _signal: ProcessSignal) -> rustix::io::Result<()> {
        Err(rustix::io::Errno::NOSYS)
    }

    pub(crate) fn try_clone(&self) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
