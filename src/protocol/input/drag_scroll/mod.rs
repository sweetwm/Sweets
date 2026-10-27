use std::time::Duration;

use smithay::utils::Serial;

use super::State;
use crate::desktop::StripGesture;

mod edge;

#[derive(Default)]
pub(in crate::protocol) struct DragScroll {
    sample: Option<Sample>,
    repair_pending: bool,
}

struct Candidate {
    serial: Serial,
    output: String,
    gesture: StripGesture,
    depth: f64,
}

struct Sample {
    candidate: Candidate,
    entered: Duration,
    sampled: Duration,
    residual: f64,
}

impl Candidate {
    fn same_edge(&self, other: &Self) -> bool {
        self.serial == other.serial
            && self.output == other.output
            && self.gesture.same_lane(other.gesture)
            && self.depth.signum() == other.depth.signum()
    }
}

impl State {
    fn drag_scroll_candidate(&self) -> Option<Candidate> {
        if self.is_session_locked() {
            return None;
        }
        let serial = self.strip_move_grab().or_else(|| self.strip_dnd_grab())?;
        let (point, output) = self.ipc_pointer_state();
        let output = output?;
        let (gesture, axes, bounds) = self.shell.drag_strip(&output)?;
        let neighbours = self
            .outputs
            .iter()
            .filter(|registered| {
                registered.output.name() != output
                    && self.output_is_powered(&registered.output.name())
            })
            .map(|registered| {
                crate::layout::LayoutRect::new(
                    registered.output.current_location().into(),
                    registered.size.into(),
                )
            });
        let depth = edge::depth(bounds, axes, (point.x, point.y), neighbours)?;
        let direction = if depth < 0.0 { -1 } else { 1 };
        if !self.shell.strip_can_pan(gesture, direction) {
            return None;
        }
        Some(Candidate {
            serial,
            output,
            gesture,
            depth,
        })
    }

    pub(in crate::protocol) fn observe_drag_scroll(&mut self) {
        let candidate = self.drag_scroll_candidate();
        if self.drag_scroll.sample.as_ref().is_some_and(|sample| {
            candidate
                .as_ref()
                .is_none_or(|candidate| !sample.candidate.same_edge(candidate))
        }) {
            self.clear_drag_scroll();
        }
    }

    pub(crate) fn clear_drag_scroll(&mut self) {
        if self.drag_scroll.sample.take().is_some() {
            tracing::debug!("drag edge scrolling stopped");
        }
    }

    pub(crate) fn drag_scroll_paces_output(&self, output: &str) -> bool {
        self.drag_scroll_candidate()
            .is_some_and(|candidate| candidate.output == output)
    }

    fn repair_drag_scroll_target(&mut self) {
        if self.drag_scroll.repair_pending && !self.shell.drag_strip_waits_for_presentation() {
            self.drag_scroll.repair_pending = false;
            self.update_pointer_focus(smithay::backend::input::InputTime::now());
        }
    }

    pub(crate) fn advance_drag_scroll(&mut self, at: Duration, ready: &[String]) {
        self.repair_drag_scroll_target();
        let Some(candidate) = self.drag_scroll_candidate() else {
            self.clear_drag_scroll();
            return;
        };
        if !ready.contains(&candidate.output) {
            return;
        }
        if self
            .drag_scroll
            .sample
            .as_ref()
            .is_none_or(|sample| !sample.candidate.same_edge(&candidate))
        {
            tracing::debug!(output = candidate.output, "drag edge scrolling entered");
            self.drag_scroll.sample = Some(Sample {
                candidate,
                entered: at,
                sampled: at,
                residual: 0.0,
            });
            self.request_redraw();
            return;
        }
        let Some(sample) = self.drag_scroll.sample.as_mut() else {
            return;
        };
        let elapsed = at
            .saturating_sub(sample.sampled)
            .min(Duration::from_millis(50));
        sample.sampled = at;
        sample.candidate = candidate;
        let after_dwell = at
            .saturating_sub(sample.entered)
            .saturating_sub(Duration::from_millis(200));
        let ramp = (after_dwell.as_secs_f64() / 0.3).min(1.0);
        let pixels =
            sample.candidate.depth * 1000.0 * ramp * elapsed.as_secs_f64() + sample.residual;
        let delta = pixels.trunc() as i32;
        sample.residual = pixels - f64::from(delta);
        let gesture = sample.candidate.gesture;
        // A held round keeps its complete source; input never reads its pending targets.
        if !self.shell.drag_strip_waits_for_presentation() {
            if delta != 0 && self.shell.pan_drag_strip(gesture, delta) {
                self.drag_scroll.repair_pending = true;
                self.sync_surface_output_membership();
            }
            self.repair_drag_scroll_target();
        }
        if self.drag_scroll_candidate().is_some() {
            self.request_redraw();
        } else {
            self.clear_drag_scroll();
        }
    }
}
