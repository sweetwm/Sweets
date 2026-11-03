use std::os::fd::{AsFd, BorrowedFd};

use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken, generic::Generic};
use nix::{
    fcntl::{FcntlArg, FdFlag, fcntl},
    sys::{
        event::{EvFlags, EventFilter, FilterFlag, KEvent, Kqueue},
        signal::{SaFlags, SigAction, SigHandler, SigSet, sigaction},
    },
};

pub(in crate::compositor) use nix::sys::signal::Signal;

use crate::compositor::State;

pub(in crate::compositor) struct Signals {
    queue: Kqueue,
    handlers: Vec<(Signal, SigAction)>,
}

impl Signals {
    pub(in crate::compositor) fn new(watched: &[Signal]) -> nix::Result<Self> {
        let queue = Kqueue::new()?;
        fcntl(&queue, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
        let changes: Vec<_> = watched
            .iter()
            .map(|signal| {
                KEvent::new(
                    *signal as usize,
                    EventFilter::EVFILT_SIGNAL,
                    EvFlags::EV_ADD,
                    FilterFlag::empty(),
                    0,
                    0,
                )
            })
            .collect();
        queue.kevent(&changes, &mut [], None)?;
        let mut source = Self {
            queue,
            handlers: Vec::new(),
        };
        let action = SigAction::new(
            SigHandler::Handler(receive_signal),
            SaFlags::SA_RESTART,
            SigSet::empty(),
        );
        for &signal in watched {
            #[expect(
                unsafe_code,
                reason = "the handler is async-signal-safe and retained until restoration"
            )]
            // SAFETY: the static handler does nothing; kqueue owns signal notification
            let previous = unsafe { sigaction(signal, &action) }?;
            source.handlers.push((signal, previous));
        }
        Ok(source)
    }
}

extern "C" fn receive_signal(_signal: nix::libc::c_int) {}

impl AsFd for Signals {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.queue.as_fd()
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        for (signal, previous) in self.handlers.iter().rev() {
            #[expect(
                unsafe_code,
                reason = "restoring the exact disposition replaced by this source"
            )]
            // SAFETY: the saved action remains valid for the lifetime of the process
            if let Err(error) = unsafe { sigaction(*signal, previous) } {
                tracing::warn!(%error, ?signal, "could not restore process signal disposition");
            }
        }
    }
}

pub(in crate::compositor) fn install(
    signals: Signals,
    handle: &LoopHandle<'static, State>,
) -> calloop::Result<RegistrationToken> {
    handle
        .insert_source(
            Generic::new(signals, Interest::READ, Mode::Level),
            |_, signals, state| {
                let empty = KEvent::new(
                    0,
                    EventFilter::EVFILT_SIGNAL,
                    EvFlags::empty(),
                    FilterFlag::empty(),
                    0,
                    0,
                );
                let mut events = [empty; 16];
                let count = signals.queue.kevent(
                    &[],
                    &mut events,
                    Some(nix::libc::timespec {
                        tv_sec: 0,
                        tv_nsec: 0,
                    }),
                )?;
                for event in events.iter().take(count) {
                    if let Ok(signal) = Signal::try_from(event.ident() as i32) {
                        state.handle_signal(signal);
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(calloop::Error::from)
}
