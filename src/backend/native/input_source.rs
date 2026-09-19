use std::{cell::Cell, rc::Rc};

use calloop::{EventSource, Poll, PostAction, Readiness, Token, TokenFactory};
use smithay::backend::{input::InputEvent, libinput::LibinputInputBackend};
use tracing::debug;

/// asks the libinput source to drain its queue on the next loop turn
#[derive(Clone, Debug, Default)]
pub(super) struct InputDrainRequest(Rc<Cell<bool>>);

impl InputDrainRequest {
    pub(super) fn request(&self) {
        self.0.set(true);
    }
}

/// smithay's libinput source, plus a synthetic readiness event on request
pub(crate) struct NativeInputSource {
    inner: LibinputInputBackend,
    drain: InputDrainRequest,
    inner_token: Option<Token>,
}

impl NativeInputSource {
    pub(super) fn new(inner: LibinputInputBackend, drain: InputDrainRequest) -> Self {
        Self {
            inner,
            drain,
            inner_token: None,
        }
    }
}

impl EventSource for NativeInputSource {
    type Event = InputEvent<LibinputInputBackend>;
    type Metadata = ();
    type Ret = ();
    type Error = std::io::Error;

    const NEEDS_EXTRA_LIFECYCLE_EVENTS: bool = true;

    fn process_events<F>(
        &mut self,
        readiness: Readiness,
        token: Token,
        callback: F,
    ) -> std::io::Result<PostAction>
    where
        F: FnMut(Self::Event, &mut ()) -> Self::Ret,
    {
        self.inner_token.get_or_insert(token);
        self.inner.process_events(readiness, token, callback)
    }

    fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.inner_token = None;
        self.inner.register(poll, factory)
    }

    fn reregister(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.inner_token = None;
        self.inner.reregister(poll, factory)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.inner_token = None;
        self.inner.unregister(poll)
    }

    fn before_sleep(&mut self) -> calloop::Result<Option<(Readiness, Token)>> {
        if !self.drain.0.get() {
            return Ok(None);
        }
        let Some(token) = self.inner_token else {
            // nothing has been delivered yet, so the first real event drains it
            debug!("libinput drain deferred until its first event");
            self.drain.0.set(false);
            return Ok(None);
        };
        self.drain.0.set(false);
        Ok(Some((
            Readiness {
                readable: true,
                writable: false,
                error: false,
            },
            token,
        )))
    }
}
