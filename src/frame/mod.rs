use std::time::Duration;

use sweets_ipc::{CursorPlane, PrimaryPlane};

mod deadline;
mod diagnostics;
pub(crate) use deadline::RenderDeadline;
pub(crate) use diagnostics::{FrameCycleKind, FrameDiagnostics};

const DEFAULT_REFRESH_INTERVAL: Duration = Duration::from_micros(16_667);
const MIN_REFRESH_INTERVAL: Duration = Duration::from_millis(1);

#[derive(Clone, Copy)]
pub(crate) struct PlaneAssignment {
    pub(crate) primary: PrimaryPlane,
    pub(crate) cursor: Option<CursorPlane>,
}

#[derive(Clone, Debug)]
pub(crate) struct FrameClock {
    refresh_interval: Duration,
    adaptive_sync: bool,
    last_submitted: Option<Duration>,
    synchronized_submission: Option<Duration>,
    last_presented: Option<Duration>,
    last_presentation_sequence: Option<u64>,
    callback_sequence: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameClockSnapshot {
    pub(crate) refresh_interval: Duration,
    pub(crate) adaptive_sync: bool,
    pub(crate) last_submitted: Option<Duration>,
    pub(crate) last_presented: Option<Duration>,
    pub(crate) last_presentation_sequence: Option<u64>,
    pub(crate) callback_sequence: u64,
}

impl FrameClock {
    pub(crate) fn new(refresh_millihertz: i32) -> Self {
        Self {
            refresh_interval: refresh_interval(refresh_millihertz),
            adaptive_sync: false,
            last_submitted: None,
            synchronized_submission: None,
            last_presented: None,
            last_presentation_sequence: None,
            callback_sequence: 0,
        }
    }

    pub(crate) fn set_refresh(&mut self, refresh_millihertz: i32) {
        let interval = refresh_interval(refresh_millihertz);
        if self.refresh_interval == interval {
            return;
        }
        self.refresh_interval = interval;
        self.reset_timing();
    }

    pub(crate) fn refresh_interval(&self) -> Duration {
        self.refresh_interval
    }

    pub(crate) fn set_adaptive_sync(&mut self, enabled: bool) {
        if self.adaptive_sync == enabled {
            return;
        }
        self.adaptive_sync = enabled;
        self.reset_timing();
    }

    pub(crate) fn adaptive_sync(&self) -> bool {
        self.adaptive_sync
    }

    pub(crate) fn next_presentation_time(&self, now: Duration) -> Duration {
        let Some(reference) = self.last_presented.or(self.synchronized_submission) else {
            return now.saturating_add(self.refresh_interval);
        };
        if now <= reference {
            return reference.saturating_add(self.refresh_interval);
        }

        let elapsed_nanos = now.saturating_sub(reference).as_nanos();
        let interval_nanos = self.refresh_interval.as_nanos().max(1);
        let steps = elapsed_nanos / interval_nanos + 1;
        if self.adaptive_sync && steps > 1 {
            return now;
        }
        let advance_nanos = interval_nanos.saturating_mul(steps).min(u64::MAX as u128) as u64;
        reference.saturating_add(Duration::from_nanos(advance_nanos))
    }

    pub(crate) fn delay_until_next_presentation(&self, now: Duration) -> Duration {
        self.next_presentation_time(now)
            .saturating_sub(now)
            .max(MIN_REFRESH_INTERVAL)
    }

    pub(crate) fn submitted(&mut self, at: Duration) -> u64 {
        self.synchronized_submission = Some(at);
        self.submitted_without_phase(at)
    }

    pub(crate) fn submitted_without_phase(&mut self, at: Duration) -> u64 {
        self.last_submitted = Some(at);
        self.advance_callback_sequence()
    }

    pub(crate) fn presented(&mut self, at: Duration, sequence: Option<u64>) {
        if !at.is_zero() && self.last_presented.is_none_or(|last| at >= last) {
            self.last_presented = Some(at);
        }
        self.last_presentation_sequence = sequence;
    }

    pub(crate) fn estimated_vblank(&mut self) -> u64 {
        self.advance_callback_sequence()
    }

    pub(crate) fn callback_sequence(&self) -> u64 {
        self.callback_sequence
    }

    pub(crate) fn snapshot(&self) -> FrameClockSnapshot {
        FrameClockSnapshot {
            refresh_interval: self.refresh_interval,
            adaptive_sync: self.adaptive_sync,
            last_submitted: self.last_submitted,
            last_presented: self.last_presented,
            last_presentation_sequence: self.last_presentation_sequence,
            callback_sequence: self.callback_sequence,
        }
    }

    pub(crate) fn reset_timing(&mut self) {
        self.last_submitted = None;
        self.synchronized_submission = None;
        self.last_presented = None;
        self.last_presentation_sequence = None;
    }

    fn advance_callback_sequence(&mut self) -> u64 {
        self.callback_sequence = self.callback_sequence.wrapping_add(1);
        self.callback_sequence
    }
}

pub(crate) fn refresh_interval(refresh_millihertz: i32) -> Duration {
    if refresh_millihertz <= 0 {
        return DEFAULT_REFRESH_INTERVAL;
    }
    Duration::from_nanos((1_000_000_000_000_u64 / refresh_millihertz as u64).max(1))
        .max(MIN_REFRESH_INTERVAL)
}

pub(crate) fn monotonic_now() -> Duration {
    smithay::utils::Clock::<smithay::utils::Monotonic>::new()
        .now()
        .into()
}

#[cfg(test)]
mod tests {
    use super::{FrameClock, refresh_interval};
    use std::time::Duration;

    #[test]
    fn converts_millihertz_to_bounded_intervals() {
        assert_eq!(refresh_interval(60_000), Duration::from_nanos(16_666_666));
        assert_eq!(refresh_interval(0), Duration::from_micros(16_667));
        assert_eq!(refresh_interval(2_000_000), Duration::from_millis(1));
    }

    #[test]
    fn predicts_the_first_refresh_instead_of_an_immediate_empty_cycle() {
        let clock = FrameClock::new(60_000);
        let now = Duration::from_secs(5);
        assert_eq!(
            clock.next_presentation_time(now),
            now + Duration::from_nanos(16_666_666)
        );
    }

    #[test]
    fn prediction_stays_on_the_latest_presentation_grid() {
        let mut clock = FrameClock::new(60_000);
        let interval = clock.refresh_interval();
        clock.presented(Duration::from_secs(2), Some(40));

        assert_eq!(
            clock.next_presentation_time(Duration::from_secs(2) + interval / 2),
            Duration::from_secs(2) + interval
        );
        assert_eq!(
            clock.next_presentation_time(Duration::from_secs(2) + interval * 3 + interval / 2),
            Duration::from_secs(2) + interval * 4
        );
    }

    #[test]
    fn submission_and_estimated_vblank_advance_distinct_cycles() {
        let mut clock = FrameClock::new(144_000);
        assert_eq!(clock.submitted(Duration::from_secs(1)), 1);
        assert_eq!(clock.callback_sequence(), 1);
        assert_eq!(clock.estimated_vblank(), 2);
        assert_eq!(clock.callback_sequence(), 2);
    }

    #[test]
    fn refresh_change_discards_stale_prediction_but_not_sequence_identity() {
        let mut clock = FrameClock::new(60_000);
        assert_eq!(clock.submitted(Duration::from_secs(3)), 1);
        clock.presented(Duration::from_secs(3), Some(1));
        clock.set_refresh(144_000);

        let now = Duration::from_secs(4);
        assert_eq!(
            clock.next_presentation_time(now),
            now + refresh_interval(144_000)
        );
        assert_eq!(clock.callback_sequence(), 1);
    }

    #[test]
    fn stale_presentation_timestamp_cannot_move_the_clock_backwards() {
        let mut clock = FrameClock::new(60_000);
        clock.presented(Duration::from_secs(8), Some(8));
        clock.presented(Duration::from_secs(7), Some(7));

        assert_eq!(
            clock.next_presentation_time(Duration::from_secs(8)),
            Duration::from_secs(8) + clock.refresh_interval()
        );
    }

    #[test]
    fn adaptive_sync_presents_immediately_after_missing_the_fixed_refresh_window() {
        let mut clock = FrameClock::new(60_000);
        let interval = clock.refresh_interval();
        clock.presented(Duration::from_secs(2), Some(40));
        clock.set_adaptive_sync(true);
        clock.presented(Duration::from_secs(2), Some(40));

        let within_window = Duration::from_secs(2) + interval / 2;
        assert_eq!(
            clock.next_presentation_time(within_window),
            Duration::from_secs(2) + interval
        );
        let missed_window = Duration::from_secs(2) + interval * 2;
        assert_eq!(clock.next_presentation_time(missed_window), missed_window);
    }

    #[test]
    fn adaptive_sync_change_discards_fixed_refresh_timing() {
        let mut clock = FrameClock::new(60_000);
        clock.presented(Duration::from_secs(2), Some(40));
        clock.set_adaptive_sync(true);

        let now = Duration::from_secs(3);
        assert_eq!(
            clock.next_presentation_time(now),
            now + clock.refresh_interval()
        );
        assert!(clock.adaptive_sync());
    }
}
