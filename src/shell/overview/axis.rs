use super::OverviewScroll;
use crate::shell::ShellState;
use smithay::utils::{Logical, Point};

#[derive(Default)]
pub(in crate::shell) struct ScrollInput {
    output: Option<String>,
    wheel: i32,
}

impl ShellState {
    pub(in crate::shell) fn observe_overview_scroll_context(
        &mut self,
        point: Option<Point<f64, Logical>>,
    ) {
        let retained = self
            .overview_scroll
            .output
            .as_deref()
            .and_then(|name| self.desktop.overview_output_bounds(name))
            .zip(point)
            .is_some_and(|(bounds, point)| {
                smithay::utils::Rectangle::<i32, Logical>::new(
                    bounds.location.into(),
                    bounds.size.into(),
                )
                .to_f64()
                .contains(point)
            });
        if !retained {
            self.forget_overview_scroll();
        }
    }

    pub(crate) fn forget_overview_scroll(&mut self) {
        self.overview_scroll = ScrollInput::default();
    }

    pub(crate) fn overview_axis(
        &mut self,
        point: Point<f64, Logical>,
        frame: &smithay::input::pointer::AxisFrame,
    ) -> bool {
        use smithay::backend::input::AxisSource;
        if !self.overview_scrolling() || self.overview_is_driven() {
            self.forget_overview_scroll();
            return false;
        }
        let output = self
            .overview_outputs()
            .into_iter()
            .find_map(|(name, bounds, _)| {
                smithay::utils::Rectangle::<i32, Logical>::new(
                    bounds.location.into(),
                    bounds.size.into(),
                )
                .to_f64()
                .contains(point)
                .then(|| name.to_owned())
            });
        if self.overview_scroll.output != output {
            self.overview_scroll = ScrollInput { output, wheel: 0 };
        }
        match frame.source {
            Some(AxisSource::Wheel | AxisSource::WheelTilt) => {
                let delta = frame
                    .v120
                    .map_or((frame.axis.1 * 8.0).round() as i32, |v| v.1);
                if delta != 0 && self.overview_scroll.wheel.signum() != delta.signum() {
                    self.overview_scroll.wheel = 0;
                }
                self.overview_scroll.wheel = self.overview_scroll.wheel.saturating_add(delta);
                let steps = self.overview_scroll.wheel / 120;
                self.overview_scroll.wheel %= 120;
                if steps != 0 {
                    self.scroll_overview(point, OverviewScroll::Steps(steps), 0.0);
                }
            }
            Some(AxisSource::Finger | AxisSource::Continuous) | None => {
                self.overview_scroll.wheel = 0;
                if frame.axis.1 != 0.0 {
                    self.scroll_overview(point, OverviewScroll::Pixels, frame.axis.1);
                }
                if frame.stop.1 {
                    self.scroll_overview(point, OverviewScroll::Snap, 0.0);
                }
            }
        }
        true
    }
}
