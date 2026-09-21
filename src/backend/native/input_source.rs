use std::{cell::Cell, rc::Rc};

use calloop::{EventSource, Poll, PostAction, Readiness, Token, TokenFactory};
use smithay::backend::{input::InputEvent, libinput::LibinputInputBackend};
use tracing::debug;

/// asks the libinput source to drain its queue on the next loop turn
#[derive(Debug, Default)]
struct InputDrainState {
    requested: Cell<bool>,
    inner_token: Cell<Option<Token>>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct InputDrainRequest(Rc<InputDrainState>);

impl InputDrainRequest {
    /// requests an ordinary Smithay drain, if calloop has revealed its token
    ///
    /// before the first polled input event, the caller must drain libinput's
    /// device initialization batch directly instead
    pub(super) fn request(&self) -> bool {
        if self.0.inner_token.get().is_none() {
            return false;
        }
        self.0.requested.set(true);
        true
    }

    fn remember_token(&self, token: Token) {
        self.0.inner_token.set(Some(token));
    }

    fn forget_token(&self) {
        self.0.inner_token.set(None);
    }
}

/// smithay's libinput source, plus a synthetic readiness event on request
pub(crate) struct NativeInputSource {
    inner: LibinputInputBackend,
    drain: InputDrainRequest,
}

impl NativeInputSource {
    pub(super) fn new(inner: LibinputInputBackend, drain: InputDrainRequest) -> Self {
        Self { inner, drain }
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
        self.drain.remember_token(token);
        self.inner.process_events(readiness, token, callback)
    }

    fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.drain.forget_token();
        self.inner.register(poll, factory)
    }

    fn reregister(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.drain.forget_token();
        self.inner.reregister(poll, factory)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.drain.forget_token();
        self.inner.unregister(poll)
    }

    fn before_sleep(&mut self) -> calloop::Result<Option<(Readiness, Token)>> {
        if !self.drain.0.requested.get() {
            return Ok(None);
        }
        let Some(token) = self.drain.0.inner_token.get() else {
            debug!("libinput drain request lost its registered token");
            self.drain.0.requested.set(false);
            return Ok(None);
        };
        self.drain.0.requested.set(false);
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

#[cfg(test)]
mod tests {
    use super::InputDrainRequest;

    #[test]
    fn drain_requires_a_token_from_the_registered_inner_source() {
        let drain = InputDrainRequest::default();

        assert!(!drain.request());
        assert!(!drain.0.requested.get());
    }
}
