use std::{collections::HashSet, time::Duration};

use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken, generic::Generic};
use rustix::{
    fd::OwnedFd,
    io::Errno,
    time::{
        ClockId, Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, clock_gettime,
        timerfd_create, timerfd_settime,
    },
};
use smithay::backend::{
    input::{Event, InputEvent, KeyState, KeyboardKeyEvent},
    libinput::LibinputInputBackend,
};
use sweets_config::PowerKey;
use tracing::{debug, warn};

use super::State;

// Smithay adds eight to the Linux KEY_POWER code for XKB.
const POWER_KEYCODE: u32 = 116 + 8;
const WAKE_WINDOW: Duration = Duration::from_secs(3);
const MIN_SUSPEND: Duration = Duration::from_secs(1);

#[derive(Clone, Copy)]
struct ClockSample {
    monotonic: Duration,
    boottime: Duration,
}

impl ClockSample {
    fn read() -> Option<Self> {
        let start = Duration::try_from(clock_gettime(ClockId::Monotonic)).ok()?;
        let boottime = Duration::try_from(clock_gettime(ClockId::Boottime)).ok()?;
        let monotonic = Duration::try_from(clock_gettime(ClockId::Monotonic)).ok()?;
        // preemption between clock reads must not look like time spent asleep
        (monotonic.saturating_sub(start) <= Duration::from_millis(10)).then_some(Self {
            monotonic,
            boottime,
        })
    }
}

struct Wake {
    observed_at: Duration,
    slept: Duration,
}

#[derive(Default)]
struct WakeClock {
    offset: Option<Duration>,
    wake: Option<Wake>,
}

impl WakeClock {
    fn observe(&mut self, sample: ClockSample) {
        let offset = sample.boottime.saturating_sub(sample.monotonic);
        if let Some(previous) = self.offset.replace(offset) {
            let slept = offset.saturating_sub(previous);
            if slept > MIN_SUSPEND {
                self.wake = Some(Wake {
                    observed_at: sample.monotonic,
                    slept,
                });
            }
        }
    }

    fn recent_sleep(&self, now: Duration) -> Option<Duration> {
        let wake = self.wake.as_ref()?;
        (now.checked_sub(wake.observed_at)? < WAKE_WINDOW).then_some(wake.slept)
    }
}

#[derive(Default)]
struct PowerKeyFilter {
    clock: Option<WakeClock>,
    suppressed: HashSet<String>,
}

impl PowerKeyFilter {
    fn observe(&mut self, sample: Option<ClockSample>) {
        if let Some(clock) = self.clock.as_mut()
            && let Some(sample) = sample
        {
            clock.observe(sample);
        }
    }

    fn suppress(
        &mut self,
        device: &str,
        edge: KeyState,
        policy: PowerKey,
        sample: impl FnOnce() -> Option<ClockSample>,
    ) -> bool {
        if edge == KeyState::Released {
            return self.suppressed.remove(device);
        }
        if self.suppressed.contains(device) {
            return true;
        }
        if !policy.inhibits_system() {
            return false;
        }
        let Some(clock) = self.clock.as_mut() else {
            return false;
        };
        let Some(sample) = sample() else {
            return false;
        };
        clock.observe(sample);
        let Some(slept) = clock.recent_sleep(sample.monotonic) else {
            return false;
        };
        self.suppressed.insert(device.to_owned());
        debug!(slept_ms = slept.as_millis(), "ignored wake power-key press");
        true
    }
}

pub(super) struct PowerKeyWake {
    pub(super) token: RegistrationToken,
    filter: PowerKeyFilter,
}

pub(super) fn install(handle: &LoopHandle<'static, State>) -> Option<PowerKeyWake> {
    let fd = match wake_notification() {
        Ok(fd) => fd,
        Err(error) => {
            warn!(%error, "could not create the wake power-key notification");
            return None;
        }
    };
    let mut filter = PowerKeyFilter {
        clock: Some(WakeClock::default()),
        ..Default::default()
    };
    filter.observe(ClockSample::read());
    match handle.insert_source(
        Generic::new(fd, Interest::READ, Mode::Level),
        |_, fd, state| {
            let action = match rustix::io::read(&**fd, &mut [0_u8; 8]) {
                Err(Errno::CANCELED) => {
                    if let Some(wake) = state.power_key_wake() {
                        wake.filter.observe(ClockSample::read());
                    }
                    PostAction::Continue
                }
                Err(Errno::AGAIN | Errno::INTR) => PostAction::Continue,
                result => {
                    warn!(?result, "wake power-key notification stopped");
                    if let Some(wake) = state.power_key_wake() {
                        wake.filter.clock = None;
                    }
                    PostAction::Remove
                }
            };
            Ok(action)
        },
    ) {
        Ok(token) => Some(PowerKeyWake { token, filter }),
        Err(error) => {
            warn!(%error, "could not register the wake power-key notification");
            None
        }
    }
}

fn wake_notification() -> rustix::io::Result<OwnedFd> {
    let fd = timerfd_create(
        TimerfdClockId::Realtime,
        TimerfdFlags::NONBLOCK | TimerfdFlags::CLOEXEC,
    )?;
    // Linux registers the disarmed timerfd for clock-change notifications on resume
    timerfd_settime(
        &fd,
        TimerfdTimerFlags::ABSTIME | TimerfdTimerFlags::CANCEL_ON_SET,
        &Itimerspec {
            it_interval: Default::default(),
            it_value: Default::default(),
        },
    )?;
    Ok(fd)
}

impl State {
    fn power_key_wake(&mut self) -> Option<&mut PowerKeyWake> {
        self.native_sources.as_mut()?.power_key_wake.as_mut()
    }

    pub(super) fn suppress_waking_power_key(
        &mut self,
        event: &InputEvent<LibinputInputBackend>,
    ) -> bool {
        match event {
            InputEvent::Keyboard { event } if event.key_code().raw() == POWER_KEYCODE => {
                let policy = self.active_config.current().general().power_key();
                self.power_key_wake().is_some_and(|wake| {
                    wake.filter.suppress(
                        event.device().sysname(),
                        event.state(),
                        policy,
                        ClockSample::read,
                    )
                })
            }
            InputEvent::DeviceRemoved { device } => {
                if let Some(wake) = self.power_key_wake() {
                    wake.filter.suppressed.remove(device.sysname());
                }
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(awake: u64, asleep: u64) -> Option<ClockSample> {
        Some(ClockSample {
            monotonic: Duration::from_secs(awake),
            boottime: Duration::from_secs(awake + asleep),
        })
    }

    fn filter() -> PowerKeyFilter {
        let mut filter = PowerKeyFilter {
            clock: Some(WakeClock::default()),
            ..Default::default()
        };
        filter.observe(sample(100, 20));
        filter
    }

    #[test]
    fn the_wake_key_can_arrive_before_the_resume_notification() {
        let mut filter = filter();
        assert!(
            filter.suppress("event1", KeyState::Pressed, PowerKey::Compositor, || {
                sample(101, 28)
            })
        );
        // a delayed kernel notification must not extend the window
        filter.observe(sample(102, 28));
        assert!(
            filter.suppress("event1", KeyState::Released, PowerKey::System, || {
                sample(104, 28)
            })
        );
        assert!(
            !filter.suppress("event1", KeyState::Pressed, PowerKey::Compositor, || {
                sample(104, 28)
            })
        );
    }

    #[test]
    fn a_resume_notification_expires_even_when_no_input_arrives() {
        let mut filter = filter();
        filter.observe(sample(101, 28));
        assert!(
            !filter.suppress("event1", KeyState::Pressed, PowerKey::Compositor, || {
                sample(105, 28)
            })
        );
        // The next suspend establishes a fresh window.
        filter.observe(sample(106, 32));
        assert!(
            filter.suppress("event1", KeyState::Pressed, PowerKey::Compositor, || {
                sample(108, 32)
            })
        );
    }

    #[test]
    fn vt_activity_and_wall_clock_notifications_do_not_open_a_window() {
        let mut filter = filter();
        filter.observe(sample(101, 20));
        assert!(
            !filter.suppress("event1", KeyState::Pressed, PowerKey::Compositor, || {
                sample(102, 20)
            })
        );
    }

    #[test]
    fn only_compositor_owned_presses_and_their_own_releases_are_consumed() {
        let mut filter = filter();
        filter.observe(sample(101, 28));
        assert!(
            !filter.suppress("event2", KeyState::Pressed, PowerKey::System, || {
                sample(101, 28)
            })
        );
        assert!(
            filter.suppress("event1", KeyState::Pressed, PowerKey::Compositor, || {
                sample(101, 28)
            })
        );
        assert!(
            !filter.suppress("event2", KeyState::Released, PowerKey::Compositor, || {
                sample(101, 28)
            })
        );
        assert!(
            filter.suppress("event1", KeyState::Released, PowerKey::System, || {
                sample(110, 28)
            })
        );
    }
}
