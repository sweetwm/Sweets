//! capped frame pacing for windows drawn on no output

use std::time::Duration;

use smithay::{output::Output, reexports::wayland_server::protocol::wl_surface::WlSurface};
use sweets_config::RenderUnfocusedFps;
use tracing::info;

use super::{
    super::super::State,
    callbacks::{PacedFrame, send_paced_surface_tree},
};

/// calloop timer request drained once per event-loop turn
pub(crate) enum RenderUnfocusedTimerUpdate {
    Unchanged,
    Cancel,
    Schedule { revision: u64, delay: Duration },
}

/// registration state for the capped pacing tick
pub(in crate::protocol) struct RenderUnfocusedPacing {
    cap: RenderUnfocusedFps,
    armed: bool,
    revision: u64,
    update: RenderUnfocusedTimerUpdate,
}

impl RenderUnfocusedPacing {
    pub(in crate::protocol) fn new(cap: RenderUnfocusedFps) -> Self {
        Self {
            cap,
            armed: false,
            revision: 0,
            update: RenderUnfocusedTimerUpdate::Unchanged,
        }
    }

    /// replaces the configured cap, disarming when its value changed so the
    /// next arm registers at the new interval instead of the old one
    fn replace_cap(&mut self, cap: RenderUnfocusedFps) {
        if self.cap == cap {
            return;
        }
        self.cap = cap;
        self.disarm();
    }

    /// arms while at least one surface is paced and cancels otherwise,
    /// reporting whether the registration changed
    fn refresh(&mut self, paced: bool) -> bool {
        match (paced, self.armed) {
            (true, false) => {
                self.armed = true;
                self.revision = self.revision.wrapping_add(1).max(1);
                self.update = RenderUnfocusedTimerUpdate::Schedule {
                    revision: self.revision,
                    delay: self.cap.interval(),
                };
                true
            }
            (false, true) => {
                self.disarm();
                true
            }
            _ => false,
        }
    }

    /// the delay a live registration reschedules itself at, or `None` when it
    /// has been superseded and must be dropped
    fn tick(&self, revision: u64) -> Option<Duration> {
        (self.armed && revision == self.revision).then(|| self.cap.interval())
    }

    fn take_update(&mut self) -> RenderUnfocusedTimerUpdate {
        std::mem::replace(&mut self.update, RenderUnfocusedTimerUpdate::Unchanged)
    }

    fn disarm(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        self.revision = self.revision.wrapping_add(1).max(1);
        self.update = RenderUnfocusedTimerUpdate::Cancel;
    }
}

impl State {
    /// recomputes hidden-surface pacing from live state
    pub(crate) fn refresh_render_unfocused_pacing(&mut self, session_presenting: bool) {
        let capture_demand = self.window_capture_demand(self.render_unfocused.cap.interval());
        self.shell.refresh_xdg_suspension(&capture_demand);
        let paced = self
            .render_unfocused_paced_surfaces(session_presenting, &capture_demand)
            .len();
        if self.render_unfocused.refresh(paced > 0) {
            info!(
                surfaces = paced,
                fps = self.render_unfocused.cap.value(),
                "{} pacing windows that are drawn nowhere",
                if paced > 0 { "started" } else { "stopped" }
            );
        }
    }

    /// applies a reloaded cap. The next arm registers at the new interval; a
    /// live registration scheduled for the old one is superseded
    pub(crate) fn replace_render_unfocused_fps(&mut self, cap: RenderUnfocusedFps) {
        self.render_unfocused.replace_cap(cap);
    }

    pub(crate) fn take_render_unfocused_timer_update(&mut self) -> RenderUnfocusedTimerUpdate {
        self.render_unfocused.take_update()
    }

    /// sends one capped round of callbacks and reports the next delay, or
    /// `None` when this registration has been superseded
    pub(crate) fn handle_render_unfocused_tick(
        &mut self,
        revision: u64,
        time: Duration,
        session_presenting: bool,
    ) -> Option<Duration> {
        let delay = self.render_unfocused.tick(revision)?;
        let capture_demand = self.window_capture_demand(self.render_unfocused.cap.interval());
        for (surface, output) in
            self.render_unfocused_paced_surfaces(session_presenting, &capture_demand)
        {
            let callbacks = send_paced_surface_tree(&surface, &output, time, PacedFrame::Unfocused);
            self.frame_diagnostics.record_callbacks(&surface, callbacks);
        }
        Some(delay)
    }

    /// registration and delivery share the same live eligibility check
    fn render_unfocused_paced_surfaces(
        &self,
        session_presenting: bool,
        capture_demand: &[crate::desktop::ViewId],
    ) -> Vec<(WlSurface, Output)> {
        if !session_presenting || self.is_session_locked() {
            return Vec::new();
        }
        self.shell
            .render_unfocused_surfaces(capture_demand)
            .into_iter()
            .filter_map(|paced| {
                let output = self.render_unfocused_output(paced.output_name.as_deref())?;
                Some((paced.surface, output))
            })
            .collect()
    }

    /// the powered output a paced surface is stamped against
    fn render_unfocused_output(&self, output_name: Option<&str>) -> Option<Output> {
        let name = output_name.or_else(|| self.shell.selected_output_name())?;
        self.outputs
            .iter()
            .find(|registered| registered.output.name() == name && registered.frame.is_active())
            .map(|registered| registered.output.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sweets_config::RenderUnfocusedFps;

    use super::{RenderUnfocusedPacing, RenderUnfocusedTimerUpdate};

    fn cap(fps: u8) -> RenderUnfocusedFps {
        RenderUnfocusedFps::new(fps).expect("a rate inside the accepted bound")
    }

    fn scheduled(update: RenderUnfocusedTimerUpdate) -> (u64, Duration) {
        match update {
            RenderUnfocusedTimerUpdate::Schedule { revision, delay } => (revision, delay),
            _ => panic!("expected a scheduled registration"),
        }
    }

    /// the delay is the whole rate enforcement, so it must come from the cap
    /// rather than from anything an output supplies
    #[test]
    fn the_registration_delay_is_the_configured_interval() {
        let mut pacing = RenderUnfocusedPacing::new(cap(15));
        assert!(pacing.refresh(true));
        let (_, delay) = scheduled(pacing.take_update());
        assert_eq!(delay, Duration::from_nanos(1_000_000_000 / 15));
        assert_eq!(pacing.tick(pacing.revision), Some(delay));
    }

    /// an unused feature must leave no timer behind at all
    #[test]
    fn nothing_paced_registers_nothing_and_releases_what_it_had() {
        let mut pacing = RenderUnfocusedPacing::new(cap(15));
        assert!(!pacing.refresh(false));
        assert!(matches!(
            pacing.take_update(),
            RenderUnfocusedTimerUpdate::Unchanged
        ));

        assert!(pacing.refresh(true));
        let (revision, _) = scheduled(pacing.take_update());
        // repeated refreshes must not re-register the source
        assert!(!pacing.refresh(true));
        assert!(matches!(
            pacing.take_update(),
            RenderUnfocusedTimerUpdate::Unchanged
        ));

        assert!(pacing.refresh(false));
        assert!(matches!(
            pacing.take_update(),
            RenderUnfocusedTimerUpdate::Cancel
        ));
        assert_eq!(pacing.tick(revision), None, "a cancelled tick is stale");
    }

    /// a registration scheduled for the previous cap would expire at the wrong
    /// delay, so changing the value must supersede it
    #[test]
    fn changing_the_cap_re_registers_at_the_new_interval() {
        let mut pacing = RenderUnfocusedPacing::new(cap(15));
        pacing.refresh(true);
        let (revision, _) = scheduled(pacing.take_update());

        pacing.replace_cap(cap(30));
        assert!(matches!(
            pacing.take_update(),
            RenderUnfocusedTimerUpdate::Cancel
        ));
        assert_eq!(pacing.tick(revision), None);

        pacing.refresh(true);
        let (new_revision, delay) = scheduled(pacing.take_update());
        assert_ne!(new_revision, revision);
        assert_eq!(delay, Duration::from_nanos(1_000_000_000 / 30));

        // an unchanged value must not disturb a live registration
        pacing.replace_cap(cap(30));
        assert!(matches!(
            pacing.take_update(),
            RenderUnfocusedTimerUpdate::Unchanged
        ));
        assert_eq!(pacing.tick(new_revision), Some(delay));
    }
}
