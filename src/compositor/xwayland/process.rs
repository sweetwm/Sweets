use std::{collections::BTreeSet, fs};

use calloop::{Interest, LoopHandle, Mode, PostAction, generic::Generic};
use tracing::warn;

use super::State;

pub(super) fn monitor_process(
    handle: &LoopHandle<'static, State>,
    process_pid: Option<i32>,
    generation: u64,
) -> Option<calloop::RegistrationToken> {
    let pid = rustix::process::Pid::from_raw(process_pid?)?;
    let pidfd = match rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::NONBLOCK) {
        Ok(pidfd) => pidfd,
        Err(error) => {
            warn!(%error, pid = pid.as_raw_nonzero().get(), "could not monitor XWayland with pidfd");
            return None;
        }
    };
    let process_handle = handle.clone();
    match handle.insert_source(
        Generic::new(pidfd, Interest::READ, Mode::Level),
        move |_, _, state| {
            state.handle_xwayland_process_exit(generation, &process_handle);
            Ok(PostAction::Remove)
        },
    ) {
        Ok(token) => Some(token),
        Err(error) => {
            warn!(%error, pid = pid.as_raw_nonzero().get(), "could not register XWayland pidfd");
            None
        }
    }
}

pub(super) fn direct_child_pids() -> BTreeSet<i32> {
    fs::read_to_string("/proc/thread-self/children")
        .ok()
        .into_iter()
        .flat_map(|children| {
            children
                .split_whitespace()
                .filter_map(|pid| pid.parse().ok())
                .collect::<Vec<_>>()
        })
        .collect()
}
