use std::time::Duration;

use super::FrameClock;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RenderPlan {
    pub(crate) start: Duration,
    pub(crate) presentation: Duration,
}

#[derive(Default)]
pub(crate) struct RenderDeadline {
    pub(crate) budget: Option<Duration>,
    pub(crate) native: bool,
    pub(crate) delayed_frames: u64,
    pub(crate) misses: u64,
    plan: Option<RenderPlan>,
    submitted_target: Option<Duration>,
}

impl RenderDeadline {
    pub(crate) fn effective_budget(&self, clock: &FrameClock) -> Option<Duration> {
        (self.native && !clock.adaptive_sync())
            .then_some(self.budget)
            .flatten()
            .map(|budget| budget.min(clock.refresh_interval()))
    }

    pub(crate) fn plan(&mut self, clock: &FrameClock, now: Duration) -> Option<RenderPlan> {
        let budget = self.effective_budget(clock)?;
        // first frame establishes the hardware grid, delaying it only guesses a phase
        clock.snapshot().last_presented?;
        if let Some(plan) = self.plan {
            return Some(plan);
        }
        let presentation = clock.next_presentation_time(now);
        let plan = RenderPlan {
            start: presentation.saturating_sub(budget),
            presentation,
        };
        if plan.start > now {
            self.delayed_frames = self.delayed_frames.saturating_add(1);
        }
        self.plan = Some(plan);
        Some(plan)
    }

    pub(crate) fn start(&self) -> Option<Duration> {
        self.plan.map(|plan| plan.start)
    }

    pub(crate) fn submitted(&mut self) {
        self.submitted_target = self.plan.take().map(|plan| plan.presentation);
    }

    pub(crate) fn presented(&mut self, at: Duration, interval: Duration) -> bool {
        // DRM timestamp jitter around the predicted boundary is not a missed refresh
        if self
            .submitted_target
            .take()
            .is_some_and(|target| at > target + interval / 2)
        {
            return self.record_miss();
        }
        false
    }

    pub(crate) fn cancel(&mut self) {
        self.plan = None;
    }

    pub(crate) fn permit_immediate(&mut self) {
        if let Some(plan) = &mut self.plan {
            plan.start = Duration::ZERO;
        }
    }

    pub(crate) fn reset(&mut self) {
        self.cancel();
        self.submitted_target = None;
    }

    fn record_miss(&mut self) -> bool {
        self.misses = self.misses.saturating_add(1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_keeps_the_cycle_and_late_wakes_do_not_skip_to_the_next_one() {
        let mut clock = FrameClock::new(60_000);
        let now = Duration::from_secs(1);
        clock.presented(now, Some(1));
        let mut deadline = RenderDeadline {
            native: true,
            budget: Some(Duration::from_millis(3)),
            ..Default::default()
        };
        let plan = deadline.plan(&clock, now).expect("known phase");
        assert_eq!(
            plan.start,
            now + clock.refresh_interval() - Duration::from_millis(3)
        );
        assert_eq!(
            deadline.plan(&clock, plan.start + clock.refresh_interval()),
            Some(plan)
        );
        deadline.submitted();
        assert!(deadline.presented(
            plan.presentation + clock.refresh_interval(),
            clock.refresh_interval()
        ));
        assert!(!deadline.presented(
            plan.presentation + clock.refresh_interval(),
            clock.refresh_interval()
        ));
        assert_eq!(deadline.misses, 1);
        assert_eq!(deadline.delayed_frames, 1);
    }

    #[test]
    fn resets_disable_stale_plans_and_higher_refresh_clamps_the_budget() {
        let mut clock = FrameClock::new(60_000);
        let now = Duration::from_secs(1);
        let mut deadline = RenderDeadline {
            native: true,
            budget: Some(Duration::from_millis(6)),
            ..Default::default()
        };
        assert_eq!(deadline.plan(&clock, now), None);
        clock.presented(now, Some(1));
        let plan = deadline.plan(&clock, now).expect("known phase");
        deadline.submitted();
        assert!(deadline.presented(
            plan.presentation + clock.refresh_interval(),
            clock.refresh_interval()
        ));
        deadline.reset();
        clock.set_refresh(240_000);
        clock.presented(now, Some(2));
        assert_eq!(deadline.plan(&clock, now).expect("new phase").start, now);
        clock.set_adaptive_sync(true);
        deadline.reset();
        assert_eq!(deadline.plan(&clock, now), None);
        clock.set_adaptive_sync(false);
        deadline.native = false;
        assert_eq!(deadline.plan(&clock, now), None);
        assert_eq!(deadline.misses, 1);
    }
}
