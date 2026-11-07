use std::{
    collections::BTreeSet,
    io, mem,
    os::fd::{AsFd, BorrowedFd},
};

use calloop::{LoopHandle, RegistrationToken};
use nix::{
    libc,
    sys::event::{EvFlags, EventFilter, FilterFlag, KEvent, Kqueue},
};
use rustix::process::{Pid, Signal, kill_process};

use super::State;

pub(super) struct ChildProcess {
    queue: Kqueue,
    pid: Pid,
}

impl AsFd for ChildProcess {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.queue.as_fd()
    }
}

impl ChildProcess {
    pub(super) fn open(pid: i32) -> io::Result<Self> {
        let pid =
            Pid::from_raw(pid).ok_or_else(|| io::Error::other("invalid XWayland child PID"))?;
        let queue = Kqueue::new()?;
        queue.kevent(
            &[KEvent::new(
                pid.as_raw_nonzero().get() as usize,
                EventFilter::EVFILT_PROC,
                EvFlags::EV_ADD | EvFlags::EV_ONESHOT,
                FilterFlag::NOTE_EXIT,
                0,
                0,
            )],
            &mut [],
            None,
        )?;
        Ok(Self { queue, pid })
    }

    pub(super) fn exit_status(&self) -> io::Result<Option<i32>> {
        let status = rustix::process::waitid(
            rustix::process::WaitId::Pid(self.pid),
            rustix::process::WaitIdOptions::EXITED
                | rustix::process::WaitIdOptions::NOWAIT
                | rustix::process::WaitIdOptions::NOHANG,
        )?;
        Ok(status.and_then(|status| status.exit_status()))
    }

    pub(super) fn signal_terminate(&self) -> io::Result<()> {
        match kill_process(self.pid, Signal::TERM) {
            Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn monitor(
        &self,
        _handle: &LoopHandle<'static, State>,
        _generation: u64,
    ) -> Option<RegistrationToken> {
        None
    }
}

pub(super) fn direct_child_pids() -> io::Result<BTreeSet<i32>> {
    let mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL];
    let mut bytes = 0;
    #[expect(
        unsafe_code,
        reason = "sysctl reads the fixed MIB and writes only the byte count"
    )]
    let result = unsafe {
        libc::sysctl(
            mib.as_ptr(),
            3,
            std::ptr::null_mut(),
            &mut bytes,
            std::ptr::null(),
            0,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let count = bytes / mem::size_of::<libc::kinfo_proc>() + 16;
    bytes = count * mem::size_of::<libc::kinfo_proc>();
    let mut processes = Vec::<libc::kinfo_proc>::with_capacity(count);
    #[expect(
        unsafe_code,
        reason = "sysctl is bounded by the allocated aligned process array"
    )]
    let result = unsafe {
        libc::sysctl(
            mib.as_ptr(),
            3,
            processes.as_mut_ptr().cast(),
            &mut bytes,
            std::ptr::null(),
            0,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if bytes > count * mem::size_of::<libc::kinfo_proc>()
        || bytes % mem::size_of::<libc::kinfo_proc>() != 0
    {
        return Err(io::Error::other("invalid process snapshot length"));
    }
    #[expect(
        unsafe_code,
        reason = "sysctl initialized the checked number of complete process records"
    )]
    unsafe {
        processes.set_len(bytes / mem::size_of::<libc::kinfo_proc>());
    }
    if processes
        .iter()
        .any(|p| p.ki_structsize as usize != mem::size_of::<libc::kinfo_proc>())
    {
        return Err(io::Error::other("process snapshot ABI mismatch"));
    }
    let parent = std::process::id().cast_signed();
    Ok(processes
        .into_iter()
        .filter(|p| p.ki_ppid == parent && p.ki_pid > 0)
        .map(|p| p.ki_pid)
        .collect())
}
