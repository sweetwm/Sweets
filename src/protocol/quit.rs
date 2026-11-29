use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use calloop::{
    LoopHandle, RegistrationToken,
    timer::{TimeoutAction, Timer},
};
use sweets_ipc::{ErrorCode, IpcError, QuitWindowsOutcome, Response, ResponseData};
use tracing::{debug, info, warn};

use super::State;
use crate::{
    desktop::ViewId,
    notify::{ModeIndicator, ModeIndicatorRequest, ModeIndicatorResult},
    shell::SceneElement,
};

const CONFIRM_WINDOW: Duration = Duration::from_secs(3);

pub(super) struct QuitState {
    notice: ModeIndicator,
    confirmation: Option<(Instant, String)>,
    close: CloseWindows,
    timer: Option<(Instant, RegistrationToken)>,
}

#[derive(Default)]
enum CloseWindows {
    #[default]
    Idle,
    Waiting(WindowDrain),
    TimedOut(usize),
}

struct WindowDrain {
    deadline: Instant,
    caller: Option<(u64, u64)>,
    asked: HashSet<ViewId>,
    remaining: Option<usize>,
    cancelled: bool,
    force: bool,
}

impl QuitState {
    pub(super) fn new(style: sweets_config::ModeIndicatorConfig) -> Self {
        Self {
            notice: ModeIndicator::quit_notice(style),
            confirmation: None,
            close: CloseWindows::Idle,
            timer: None,
        }
    }

    fn sync_notice(&mut self) -> bool {
        let text = if let Some((_, trigger)) = &self.confirmation {
            Some(format!("Press {trigger} again to quit"))
        } else {
            match &self.close {
                CloseWindows::Waiting(drain) => drain
                    .remaining
                    .map(|remaining| format!("Closing windows… {remaining} still open")),
                CloseWindows::TimedOut(remaining) => Some(format!(
                    "Quit timed out with {remaining} still open. Request Close Windows again to quit."
                )),
                CloseWindows::Idle => None,
            }
        };
        self.notice.show(text.as_deref())
    }

    fn deadline(&self) -> Option<Instant> {
        let confirmation = self.confirmation.as_ref().map(|(deadline, _)| *deadline);
        let close = match &self.close {
            CloseWindows::Waiting(drain) => Some(drain.deadline),
            _ => None,
        };
        confirmation.into_iter().chain(close).min()
    }

    fn confirm_press(&mut self, trigger: Option<&str>, now: Instant) -> bool {
        if self
            .confirmation
            .as_ref()
            .is_some_and(|(deadline, _)| now < *deadline)
        {
            return true;
        }
        self.confirmation = Some((
            now + CONFIRM_WINDOW,
            trigger.unwrap_or("quit action").to_owned(),
        ));
        false
    }

    fn expire_confirmation(&mut self, now: Instant) -> bool {
        if self
            .confirmation
            .as_ref()
            .is_some_and(|(deadline, _)| now >= *deadline)
        {
            self.confirmation = None;
            return self.sync_notice();
        }
        false
    }

    pub(super) fn outputs_changed(&mut self) {
        self.notice.outputs_changed();
    }

    pub(super) fn bar_changed(&mut self) {
        self.notice.bar_changed();
    }

    pub(super) fn notice_is_open(&self) -> bool {
        self.notice.is_open()
    }

    pub(super) fn contains_point(
        &self,
        point: smithay::utils::Point<f64, smithay::utils::Logical>,
    ) -> bool {
        self.notice.contains_point(point)
    }

    pub(super) fn scene_elements(&self) -> Vec<SceneElement> {
        self.notice.scene_elements()
    }
}

impl State {
    pub(crate) fn request_quit(&mut self, mode: sweets_config::QuitMode, trigger: Option<&str>) {
        match mode {
            sweets_config::QuitMode::CloseWindows => {
                if let Err(error) = self.begin_quit_close_windows(None) {
                    debug!(?error, "refused close-windows binding");
                }
            }
            sweets_config::QuitMode::Confirm
                if !self.quit.confirm_press(trigger, Instant::now()) =>
            {
                let style = self.active_config.current().mode_indicator().clone();
                self.quit.notice.replace_style(&style);
                self.redraw_requested |= self.quit.sync_notice();
            }
            sweets_config::QuitMode::Confirm | sweets_config::QuitMode::Now => {
                self.shutdown_requested = true;
                self.clear_quit_confirmation();
                info!("quit binding requested compositor shutdown");
            }
        }
    }

    pub(crate) fn begin_quit_close_windows(
        &mut self,
        caller: Option<(u64, u64)>,
    ) -> Result<(), IpcError> {
        if self.is_session_locked() {
            return Err(IpcError::new(
                ErrorCode::Locked,
                "close-windows quit is unavailable while locked",
            ));
        }
        if self.shutdown_requested || matches!(self.quit.close, CloseWindows::Waiting(_)) {
            return Err(IpcError::new(
                ErrorCode::Unavailable,
                "a quit request is already in progress",
            ));
        }
        let force = matches!(self.quit.close, CloseWindows::TimedOut(_));
        let config = self.active_config.current();
        let deadline = Instant::now() + config.general().quit_timeout();
        let style = config.mode_indicator().clone();
        self.quit.notice.replace_style(&style);
        self.quit.confirmation = None;
        self.quit.close = CloseWindows::Waiting(WindowDrain {
            deadline,
            caller,
            asked: HashSet::new(),
            remaining: None,
            cancelled: false,
            force,
        });
        debug!(force, "accepted close-windows quit");
        Ok(())
    }

    pub(crate) fn clear_quit_confirmation(&mut self) {
        if self.quit.confirmation.take().is_some() {
            self.redraw_requested |= self.quit.sync_notice();
        }
    }

    pub(crate) fn cancel_quit_close_windows(&mut self) {
        match &mut self.quit.close {
            CloseWindows::Waiting(drain) => drain.cancelled = true,
            CloseWindows::TimedOut(_) => self.quit.close = CloseWindows::Idle,
            CloseWindows::Idle => return,
        }
        self.redraw_requested |= self.quit.sync_notice();
    }

    pub(crate) fn service_quit(&mut self, handle: &LoopHandle<'static, State>) {
        let now = Instant::now();
        self.redraw_requested |= self.quit.expire_confirmation(now);
        self.service_window_drain(handle, now);
        let deadline = self.quit.deadline();
        if deadline == self.quit.timer.map(|(when, _)| when) {
            return;
        }
        if let Some((_, token)) = self.quit.timer.take() {
            handle.remove(token);
        }
        if let Some(deadline) = deadline {
            match handle.insert_source(Timer::from_deadline(deadline), |_, _, state| {
                state.quit.timer = None;
                TimeoutAction::Drop
            }) {
                Ok(token) => self.quit.timer = Some((deadline, token)),
                Err(error) => {
                    warn!(%error, "could not schedule quit deadline");
                    self.finish_quit_before_shutdown(handle, false);
                    self.clear_quit_confirmation();
                }
            }
        }
    }

    fn service_window_drain(&mut self, handle: &LoopHandle<'static, State>, now: Instant) {
        if !matches!(self.quit.close, CloseWindows::Waiting(_)) {
            return;
        }
        let CloseWindows::Waiting(mut drain) = std::mem::take(&mut self.quit.close) else {
            return;
        };
        let result = if drain.cancelled || self.is_session_locked() {
            QuitWindowsOutcome::Cancelled
        } else if drain.force || self.shutdown_requested {
            self.shutdown_requested = true;
            QuitWindowsOutcome::Quitting
        } else {
            let expired = now >= drain.deadline;
            let (remaining, x11) = self.shell.request_quit_closes(&mut drain.asked, !expired);
            for window in x11 {
                self.request_polite_x11_quit_close(window);
            }
            if remaining == 0 {
                self.shutdown_requested = true;
                QuitWindowsOutcome::Quitting
            } else if expired {
                self.quit.close = CloseWindows::TimedOut(remaining);
                QuitWindowsOutcome::TimedOut { remaining }
            } else {
                let changed = drain.remaining.replace(remaining) != Some(remaining);
                self.quit.close = CloseWindows::Waiting(drain);
                if changed {
                    self.redraw_requested |= self.quit.sync_notice();
                }
                return;
            }
        };
        self.finish_window_drain(drain, result, handle);
    }

    fn finish_window_drain(
        &mut self,
        drain: WindowDrain,
        result: QuitWindowsOutcome,
        handle: &LoopHandle<'static, State>,
    ) {
        self.redraw_requested |= self.quit.sync_notice();
        if let Some((client, request)) = drain.caller {
            self.ipc.finish_interactive(
                client,
                &Response::success(request, ResponseData::QuitWindows(result)),
                handle,
            );
        }
        info!(?result, "finished close-windows quit");
    }

    pub(crate) fn finish_quit_before_shutdown(
        &mut self,
        handle: &LoopHandle<'static, State>,
        succeeded: bool,
    ) {
        if let Some((_, token)) = self.quit.timer.take() {
            handle.remove(token);
        }
        if let CloseWindows::Waiting(drain) = std::mem::take(&mut self.quit.close) {
            let result = if succeeded && !drain.cancelled && !self.is_session_locked() {
                QuitWindowsOutcome::Quitting
            } else {
                QuitWindowsOutcome::Cancelled
            };
            self.finish_window_drain(drain, result, handle);
        }
    }

    pub(crate) fn take_quit_notice_request(&mut self) -> Option<ModeIndicatorRequest> {
        let outputs = self.inset_output_specs();
        self.quit.notice.take_render_request(outputs)
    }

    pub(crate) fn retry_quit_notice_render(&mut self) {
        self.quit.notice.retry_render();
    }

    pub(crate) fn apply_quit_notice_result(&mut self, result: ModeIndicatorResult) {
        self.redraw_requested |= self.quit.notice.apply(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_expired_confirmation_does_not_quit() {
        let mut quit = QuitState::new(sweets_config::ModeIndicatorConfig::default());
        let now = Instant::now();
        assert!(!quit.confirm_press(None, now));
        assert!(quit.confirm_press(None, now + Duration::from_secs(1)));
        assert!(!quit.confirm_press(None, now + CONFIRM_WINDOW));
        assert!(quit.confirm_press(None, now + CONFIRM_WINDOW + Duration::from_secs(1)));
    }

    #[test]
    fn a_prior_deadline_cannot_expire_a_new_confirmation() {
        let mut quit = QuitState::new(sweets_config::ModeIndicatorConfig::default());
        let now = Instant::now();
        assert!(!quit.confirm_press(None, now));
        let first = quit.deadline().expect("confirmation deadline");
        quit.confirmation = None;
        assert!(!quit.confirm_press(None, now + Duration::from_secs(1)));
        quit.expire_confirmation(first);
        assert!(quit.confirm_press(None, first));
    }
}
