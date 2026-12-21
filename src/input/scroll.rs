use smithay::{
    backend::input::{Axis, AxisSource},
    input::pointer::AxisFrame,
};
use sweets_config::{OpeningPolicy, ScrollDirection, ScrollFactor};

/// value of one wheel detent in the `v120` units libinput reports
const DETENT: i32 = 120;

/// accumulated fraction of a detent, so a high-resolution wheel that reports
/// many small steps per notch still fires a binding once per notch
#[derive(Default)]
pub(super) struct ScrollTicks {
    horizontal: i32,
    vertical: i32,
}

impl ScrollTicks {
    /// discards a partial detent, so a gesture the compositor did not consume
    /// cannot complete one later
    pub(super) fn reset(&mut self) {
        self.horizontal = 0;
        self.vertical = 0;
    }

    /// returns the direction of the detent this frame completed, if any
    pub(super) fn accumulate(&mut self, frame: &AxisFrame) -> Option<ScrollDirection> {
        // only a wheel is discretized. A touchpad reports a continuous
        // distance, which this file deliberately does not translate
        if !matches!(
            frame.source,
            Some(smithay::backend::input::AxisSource::Wheel)
                | Some(smithay::backend::input::AxisSource::WheelTilt)
        ) {
            self.reset();
            return None;
        }
        self.step(Axis::Vertical, frame)
            .or_else(|| self.step(Axis::Horizontal, frame))
    }

    fn step(&mut self, axis: Axis, frame: &AxisFrame) -> Option<ScrollDirection> {
        let delta = discrete_delta(axis, frame);
        if delta == 0 {
            return None;
        }
        let accumulated = match axis {
            Axis::Horizontal => &mut self.horizontal,
            Axis::Vertical => &mut self.vertical,
        };
        // a reversal abandons whatever the previous direction had gathered
        if accumulated.signum() != delta.signum() {
            *accumulated = 0;
        }
        *accumulated = accumulated.saturating_add(delta);
        if accumulated.abs() < DETENT {
            return None;
        }
        let direction = match (axis, *accumulated > 0) {
            (Axis::Vertical, true) => ScrollDirection::Down,
            (Axis::Vertical, false) => ScrollDirection::Up,
            (Axis::Horizontal, true) => ScrollDirection::Right,
            (Axis::Horizontal, false) => ScrollDirection::Left,
        };
        *accumulated %= DETENT;
        Some(direction)
    }
}

/// one frame's travel along an axis, in `v120` units
fn discrete_delta(axis: Axis, frame: &AxisFrame) -> i32 {
    let index = match axis {
        Axis::Horizontal => 0,
        Axis::Vertical => 1,
    };
    if let Some(v120) = frame.v120 {
        return match index {
            0 => v120.0,
            _ => v120.1,
        };
    }
    let amount = match index {
        0 => frame.axis.0,
        _ => frame.axis.1,
    };
    (amount * f64::from(DETENT) / 15.0) as i32
}

/// factors resolved from the protocol pointer recipient's opening rule
#[derive(Clone, Copy)]
pub(crate) struct WindowScrollFactors {
    regular: ScrollFactor,
    finger: ScrollFactor,
}

impl Default for WindowScrollFactors {
    fn default() -> Self {
        Self {
            regular: ScrollFactor::DEFAULT,
            finger: ScrollFactor::DEFAULT,
        }
    }
}

impl WindowScrollFactors {
    pub(crate) fn from_policy(policy: &OpeningPolicy) -> Self {
        let regular = policy.scroll_factor().unwrap_or(ScrollFactor::DEFAULT);
        let finger = policy.touchpad_scroll_factor().unwrap_or(regular);
        Self { regular, finger }
    }

    pub(super) fn for_source(&self, source: Option<AxisSource>) -> ScrollFactor {
        if source == Some(AxisSource::Finger) {
            self.finger
        } else {
            self.regular
        }
    }
}

/// combines device and window factors while carrying fractional wheel units
#[derive(Default)]
pub(super) struct ScrollScaler {
    source: Option<AxisSource>,
    remainder: (f64, f64),
}

impl ScrollScaler {
    pub(super) fn reset(&mut self) {
        self.remainder = (0.0, 0.0);
    }

    pub(super) fn record_source(&mut self, source: Option<AxisSource>) {
        if self.source != source {
            self.source = source;
            self.reset();
        }
    }

    pub(super) fn scale(
        &mut self,
        mut frame: AxisFrame,
        device: ScrollFactor,
        window: ScrollFactor,
    ) -> AxisFrame {
        if device.is_default() && window.is_default() {
            self.reset();
            return frame;
        }
        let horizontal = device.horizontal().as_f64() * window.horizontal().as_f64();
        let vertical = device.vertical().as_f64() * window.vertical().as_f64();
        frame.axis = (frame.axis.0 * horizontal, frame.axis.1 * vertical);
        frame.v120 = frame.v120.map(|(left, up)| {
            (
                carry(&mut self.remainder.0, left, horizontal),
                carry(&mut self.remainder.1, up, vertical),
            )
        });
        frame
    }
}

fn carry(remainder: &mut f64, value: i32, factor: f64) -> i32 {
    if value == 0 {
        return 0;
    }
    // a reversal drops what the other direction had gathered
    if remainder.signum() != f64::from(value).signum() {
        *remainder = 0.0;
    }
    let exact = f64::from(value) * factor + *remainder;
    // absorbs float error so 5.999... is not delivered as 5
    let whole = (exact + exact.signum() * 1e-9).trunc();
    *remainder = exact - whole;
    whole as i32
}

#[cfg(test)]
mod tests {
    use smithay::{
        backend::input::{Axis, AxisSource, InputTime},
        input::pointer::AxisFrame,
    };
    use sweets_config::ScrollDirection;

    use super::{ScrollScaler, ScrollTicks, WindowScrollFactors};
    use crate::input::InputState;

    fn wheel(v120: i32) -> AxisFrame {
        AxisFrame::new(InputTime::from_millis(0))
            .source(AxisSource::Wheel)
            .v120(Axis::Vertical, v120)
            .value(Axis::Vertical, f64::from(v120) * 15.0 / 120.0)
    }

    #[test]
    fn a_high_resolution_wheel_fires_once_per_detent() {
        let mut ticks = ScrollTicks::default();
        assert_eq!(ticks.accumulate(&wheel(40)), None);
        assert_eq!(ticks.accumulate(&wheel(40)), None);
        assert_eq!(
            ticks.accumulate(&wheel(40)),
            Some(ScrollDirection::Down),
            "three eighth-turns complete exactly one detent"
        );
        assert_eq!(ticks.accumulate(&wheel(40)), None);
    }

    #[test]
    fn a_reversal_abandons_the_partial_detent() {
        let mut ticks = ScrollTicks::default();
        assert_eq!(ticks.accumulate(&wheel(80)), None);
        assert_eq!(ticks.accumulate(&wheel(-80)), None);
        assert_eq!(
            ticks.accumulate(&wheel(-40)),
            Some(ScrollDirection::Up),
            "the reversed direction starts from zero rather than from -160"
        );
    }

    #[test]
    fn a_touchpad_distance_is_not_discretized() {
        let mut ticks = ScrollTicks::default();
        let frame = AxisFrame::new(InputTime::from_millis(0))
            .source(AxisSource::Finger)
            .value(Axis::Vertical, 240.0);
        assert_eq!(ticks.accumulate(&frame), None);
    }

    fn uniform(value: f64) -> sweets_config::ScrollFactor {
        sweets_config::ScrollFactor::uniform(
            sweets_config::ScrollAxisFactor::new(value).expect("the test factor is in range"),
        )
    }

    #[test]
    fn interleaved_wheel_axes_keep_independent_remainders() {
        let run = |axes| {
            let mut scaler = ScrollScaler::default();
            let mut totals = (0, 0);
            for axis in axes {
                let frame = AxisFrame::new(InputTime::from_millis(0))
                    .source(AxisSource::Wheel)
                    .v120(axis, 15);
                let (horizontal, vertical) = scaler
                    .scale(frame, uniform(0.1), uniform(1.0))
                    .v120
                    .expect("wheel v120");
                totals.0 += horizontal;
                totals.1 += vertical;
            }
            totals
        };
        use Axis::{Horizontal, Vertical};
        assert_eq!(run([Horizontal, Horizontal, Vertical, Vertical]), (3, 3));
        assert_eq!(run([Horizontal, Vertical, Horizontal, Vertical]), (3, 3));
    }

    #[test]
    fn only_native_finger_scroll_uses_the_touchpad_override() {
        let config = sweets_config::load_source(
            "/test/scroll.lua",
            br#"
            sweets.window_rule({ app_id = "matched", scroll_factor = 0.75,
                touchpad_scroll_factor = { horizontal = 0.25 } })
            sweets.window_rule({ app_id = "fallback", scroll_factor = 0.75 })
        "#,
        )
        .expect("valid rule");
        let factors = |app| {
            let identity =
                sweets_config::ViewIdentity::xdg(Some(String::from(app)), None, false, false);
            WindowScrollFactors::from_policy(
                &config
                    .resolve_opening_policy(&identity)
                    .expect("opening policy"),
            )
        };
        let mut input = InputState::new(&config);
        input.window_scroll_factors = factors("matched");
        let raw = AxisFrame::new(InputTime::from_millis(7))
            .value(Axis::Horizontal, 16.0)
            .value(Axis::Vertical, 32.0);
        let device = uniform(0.5);

        for source in [
            AxisSource::Wheel,
            AxisSource::WheelTilt,
            AxisSource::Continuous,
        ] {
            let frame = input.scale_scroll(raw.source(source), device, true);
            assert_eq!(frame.axis, (6.0, 12.0), "{source:?}");
        }
        let finger = raw.source(AxisSource::Finger);
        assert_eq!(input.scale_scroll(finger, device, true).axis, (2.0, 16.0));
        assert_eq!(input.scale_scroll(finger, device, false).axis, raw.axis);

        let stop = AxisFrame::new(raw.time)
            .source(AxisSource::Finger)
            .stop(Axis::Vertical);
        let delivered = input.scale_scroll(stop, device, true);
        assert_eq!(delivered.axis, (0.0, 0.0));
        assert_eq!(delivered.stop, stop.stop);
        assert_eq!(delivered.source, stop.source);

        input.window_scroll_factors = factors("fallback");
        assert_eq!(input.scale_scroll(finger, device, true).axis, (6.0, 12.0));
    }

    #[test]
    fn a_source_change_discards_wheel_carry_even_when_the_frame_is_consumed() {
        let mut input = InputState::new(&sweets_config::Config::default());
        let small_tick = wheel(1);
        let device = uniform(0.5);
        input.record_scroll_frame(&small_tick);
        assert_eq!(
            input.scale_scroll(small_tick, device, true).v120,
            Some((0, 0))
        );
        let finger = AxisFrame::new(small_tick.time)
            .source(AxisSource::Finger)
            .stop(Axis::Vertical);
        input.record_scroll_frame(&finger);
        input.record_scroll_frame(&small_tick);
        assert_eq!(
            input.scale_scroll(small_tick, device, true).v120,
            Some((0, 0))
        );
        input.record_scroll_frame(&small_tick);
        assert_eq!(
            input.scale_scroll(small_tick, device, true).v120,
            Some((0, 1))
        );
    }

    #[test]
    fn focus_change_discards_fractional_wheel_units() {
        let mut scaler = ScrollScaler::default();
        assert_eq!(
            scaler.scale(wheel(1), uniform(0.5), uniform(1.0)).v120,
            Some((0, 0))
        );
        scaler.reset();
        assert_eq!(
            scaler.scale(wheel(1), uniform(0.5), uniform(1.0)).v120,
            Some((0, 0))
        );
        assert_eq!(
            scaler.scale(wheel(2), uniform(0.5), uniform(1.0)).v120,
            Some((0, 1))
        );
    }

    #[test]
    fn device_and_window_factors_share_one_carry() {
        let mut scaler = ScrollScaler::default();
        assert_eq!(
            scaler.scale(wheel(15), uniform(0.5), uniform(0.5)).v120,
            Some((0, 3))
        );
        assert_eq!(
            scaler.scale(wheel(15), uniform(0.5), uniform(0.5)).v120,
            Some((0, 4))
        );
    }

    #[test]
    fn a_small_factor_still_scrolls_a_high_resolution_wheel() {
        let factor = uniform(0.05);
        let mut scaler = ScrollScaler::default();
        let delivered: i32 = (0..8)
            .filter_map(|_| scaler.scale(wheel(15), factor, uniform(1.0)).v120)
            .map(|(_, vertical)| vertical)
            .sum();
        assert_eq!(delivered, 6, "one detent at 0.05 is six v120 units");
        let reversed = scaler.scale(wheel(-120), factor, uniform(1.0)).v120;
        assert_eq!(reversed, Some((0, -6)), "a reversal starts from zero");
    }
}
