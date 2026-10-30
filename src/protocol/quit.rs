use std::time::{Duration, Instant};

use super::State;
use crate::notify::{ModeIndicator, ModeIndicatorRequest, ModeIndicatorResult};
use crate::shell::SceneElement;

const CONFIRM_WINDOW: Duration = Duration::from_secs(3);

pub(super) struct QuitConfirmation {
    notice: ModeIndicator,
    deadline: Option<Instant>,
    generation: u64,
    timer_pending: bool,
}

impl QuitConfirmation {
    pub(super) fn new(style: sweets_config::ModeIndicatorConfig) -> Self {
        Self {
            notice: ModeIndicator::quit_notice(style),
            deadline: None,
            generation: 0,
            timer_pending: false,
        }
    }

    /// returns true only when this invocation should end the session
    fn press(
        &mut self,
        confirm: bool,
        trigger: Option<&str>,
        now: Instant,
        style: &sweets_config::ModeIndicatorConfig,
    ) -> (bool, bool) {
        if !confirm || self.deadline.is_some_and(|deadline| now < deadline) {
            let redraw = self.clear();
            return (true, redraw);
        }
        // An expired arm is replaced even if its timer has not fired yet.
        self.clear();
        self.notice.replace_style(style);
        let label = trigger.unwrap_or("quit action");
        let redraw = self
            .notice
            .show(Some(&format!("Press {label} again to quit")));
        self.generation = self.generation.wrapping_add(1).max(1);
        self.deadline = Some(now + CONFIRM_WINDOW);
        self.timer_pending = true;
        (false, redraw)
    }

    fn clear(&mut self) -> bool {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.deadline = None;
        self.timer_pending = false;
        self.notice.show(None)
    }

    fn take_deadline(&mut self, now: Instant) -> Option<(u64, Duration)> {
        if !self.timer_pending {
            return None;
        }
        self.timer_pending = false;
        self.deadline
            .map(|deadline| (self.generation, deadline.saturating_duration_since(now)))
    }

    fn expire(&mut self, generation: u64, now: Instant) -> bool {
        if generation != self.generation {
            return false;
        }
        let Some(deadline) = self.deadline else {
            return false;
        };
        if now < deadline {
            self.timer_pending = true;
            return false;
        }
        self.clear()
    }

    pub(super) fn outputs_changed(&mut self) {
        self.notice.outputs_changed();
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
    pub(super) fn take_render_request(
        &mut self,
        outputs: Vec<crate::notify::IndicatorOutputSpec>,
    ) -> Option<ModeIndicatorRequest> {
        self.notice.take_render_request(outputs)
    }
    pub(super) fn retry_render(&mut self) {
        self.notice.retry_render();
    }
    pub(super) fn apply(&mut self, result: ModeIndicatorResult) -> bool {
        self.notice.apply(result)
    }
}

impl State {
    pub(crate) fn request_quit(
        &mut self,
        confirm: bool,
        trigger: Option<&str>,
        style: &sweets_config::ModeIndicatorConfig,
    ) -> bool {
        let (quit, redraw) = self
            .quit_confirmation
            .press(confirm, trigger, Instant::now(), style);
        self.redraw_requested |= redraw;
        quit
    }

    pub(crate) fn clear_quit_confirmation(&mut self) {
        self.redraw_requested |= self.quit_confirmation.clear();
    }

    pub(crate) fn take_quit_confirmation_deadline(&mut self) -> Option<(u64, Duration)> {
        self.quit_confirmation.take_deadline(Instant::now())
    }

    pub(crate) fn handle_quit_confirmation_timeout(&mut self, generation: u64) {
        self.redraw_requested |= self.quit_confirmation.expire(generation, Instant::now());
    }

    pub(crate) fn take_quit_notice_request(&mut self) -> Option<ModeIndicatorRequest> {
        let outputs = self.inset_output_specs();
        self.quit_confirmation.take_render_request(outputs)
    }

    pub(crate) fn retry_quit_notice_render(&mut self) {
        self.quit_confirmation.retry_render();
    }

    pub(crate) fn apply_quit_notice_result(&mut self, result: ModeIndicatorResult) {
        self.redraw_requested |= self.quit_confirmation.apply(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_arms_confirms_expires_and_clears() {
        let mut quit = QuitConfirmation::new(sweets_config::ModeIndicatorConfig::default());
        let now = Instant::now();
        let style = sweets_config::ModeIndicatorConfig::default();
        assert_eq!(
            quit.press(true, Some("MOD+Shift+Q"), now, &style),
            (false, true)
        );
        assert!(quit.take_render_request(Vec::new()).is_some());
        assert!(quit.take_deadline(now).is_some());
        assert!(
            quit.press(
                true,
                Some("MOD+Shift+Q"),
                now + Duration::from_secs(1),
                &style
            )
            .0
        );
        assert!(quit.scene_elements().is_empty());
        assert!(
            !quit
                .press(true, None, now + Duration::from_secs(4), &style)
                .0
        );
        assert!(
            !quit
                .press(true, None, now + Duration::from_secs(8), &style)
                .0
        );
        // no worker result has arrived, so there are no pixels to redraw yet
        assert!(!quit.clear());
        assert!(quit.deadline.is_none());
        assert!(
            quit.press(false, None, now + Duration::from_secs(9), &style)
                .0
        );
    }

    #[test]
    fn stale_timer_cannot_clear_new_arm() {
        let mut quit = QuitConfirmation::new(sweets_config::ModeIndicatorConfig::default());
        let now = Instant::now();
        let style = sweets_config::ModeIndicatorConfig::default();
        quit.press(true, None, now, &style);
        let old = quit.take_deadline(now).expect("armed deadline").0;
        quit.clear();
        quit.press(true, None, now + Duration::from_secs(1), &style);
        assert!(!quit.expire(old, now + Duration::from_secs(4)));
        assert!(quit.deadline.is_some());
    }
}
