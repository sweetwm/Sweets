use calloop::{LoopHandle, RegistrationToken};

pub(in crate::compositor) use calloop::signals::{Signal, Signals};

use crate::compositor::State;

pub(in crate::compositor) fn install(
    signals: Signals,
    handle: &LoopHandle<'static, State>,
) -> calloop::Result<RegistrationToken> {
    handle
        .insert_source(signals, |event, _, state| {
            state.handle_signal(event.signal());
        })
        .map_err(calloop::Error::from)
}
