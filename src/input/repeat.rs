use std::time::Duration;

use smithay::backend::input::Keycode;
use tracing::debug;

/// calloop timer request drained once per event-loop turn
pub(crate) enum BindingRepeatTimerUpdate {
    Unchanged,
    Cancel,
    Schedule { revision: u64, delay: Duration },
}

/// why a held binding stopped repeating
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BindingRepeatCancel {
    Released,
    OtherKeyPressed,
    KeyNotHeld,
    BindingsReplaced,
    ModeChanged,
    SessionLockChanged,
    PointerGrab,
    ShortcutsInhibited,
    SessionPaused,
    KeymapChanged,
    RepeatSettingsChanged,
    InputCleared,
}

/// sweets.keyboard repeat settings, which a held binding follows so it
/// cannot disagree with the keyboard being typed on
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct KeyRepeat {
    delay: Duration,
    /// absent when the rate is zero, which turns repeating off
    interval: Option<Duration>,
}

impl KeyRepeat {
    pub(crate) fn from_config(config: &sweets_config::KeyboardConfig) -> Self {
        let rate = u64::try_from(config.repeat_rate()).unwrap_or(0);
        Self {
            delay: Duration::from_millis(u64::try_from(config.repeat_delay()).unwrap_or(0)),
            interval: (rate > 0).then(|| Duration::from_micros(1_000_000 / rate)),
        }
    }
}

/// one repeating binding and where its trie node lives
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::input) struct HeldBinding {
    pub(in crate::input) keycode: Keycode,
    pub(in crate::input) mode: usize,
    pub(in crate::input) node: usize,
    /// lock state it was matched under. Any change ends the repeat
    pub(in crate::input) locked: bool,
    pub(in crate::input) allows_inhibited: bool,
}

/// the one binding a held key repeats. It is bounded by that key being held,
/// and every path that can lose the release cancels it
pub(in crate::input) struct BindingRepeat {
    key_repeat: KeyRepeat,
    held: Option<HeldBinding>,
    revision: u64,
    update: BindingRepeatTimerUpdate,
}

impl BindingRepeat {
    pub(in crate::input) fn new(key_repeat: KeyRepeat) -> Self {
        Self {
            key_repeat,
            held: None,
            revision: 0,
            update: BindingRepeatTimerUpdate::Unchanged,
        }
    }

    pub(in crate::input) fn held(&self) -> Option<HeldBinding> {
        self.held
    }

    /// arms the repeat for a binding whose press just matched
    pub(in crate::input) fn start(&mut self, held: HeldBinding) {
        self.cancel(BindingRepeatCancel::OtherKeyPressed);
        if self.key_repeat.interval.is_none() {
            debug!("declined a binding repeat because keyboard repeat_rate is zero");
            return;
        }
        self.held = Some(held);
        self.revision = self.revision.wrapping_add(1).max(1);
        self.update = BindingRepeatTimerUpdate::Schedule {
            revision: self.revision,
            delay: self.key_repeat.delay,
        };
        debug!(keycode = ?held.keycode, "started repeating a held binding");
    }

    /// stops the repeat, returning whether one was running
    pub(in crate::input) fn cancel(&mut self, reason: BindingRepeatCancel) -> bool {
        let Some(held) = self.held.take() else {
            return false;
        };
        self.revision = self.revision.wrapping_add(1).max(1);
        self.update = BindingRepeatTimerUpdate::Cancel;
        debug!(keycode = ?held.keycode, ?reason, "stopped repeating a held binding");
        true
    }

    /// the binding a live registration fires for and the interval to the next
    /// tick, or nothing when the registration is stale
    pub(in crate::input) fn tick(&self, revision: u64) -> Option<(HeldBinding, Duration)> {
        let held = self.held.filter(|_| revision == self.revision)?;
        Some((held, self.key_repeat.interval?))
    }

    pub(in crate::input) fn replace_key_repeat(&mut self, key_repeat: KeyRepeat) {
        if self.key_repeat == key_repeat {
            return;
        }
        self.key_repeat = key_repeat;
        // the live registration was scheduled under the old delay and rate
        self.cancel(BindingRepeatCancel::RepeatSettingsChanged);
    }

    pub(in crate::input) fn take_update(&mut self) -> BindingRepeatTimerUpdate {
        std::mem::replace(&mut self.update, BindingRepeatTimerUpdate::Unchanged)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use smithay::backend::input::Keycode;

    use super::{BindingRepeat, BindingRepeatTimerUpdate, HeldBinding, KeyRepeat};

    const REPEAT: KeyRepeat = KeyRepeat {
        delay: Duration::from_millis(300),
        interval: Some(Duration::from_millis(40)),
    };

    fn held(code: u32) -> HeldBinding {
        HeldBinding {
            keycode: Keycode::new(code),
            mode: 0,
            node: 1,
            locked: false,
            allows_inhibited: false,
        }
    }

    fn scheduled(repeat: &mut BindingRepeat) -> (u64, Duration) {
        match repeat.take_update() {
            BindingRepeatTimerUpdate::Schedule { revision, delay } => (revision, delay),
            _ => panic!("expected a scheduled registration"),
        }
    }

    #[test]
    fn a_held_binding_waits_the_delay_then_ticks_at_the_rate() {
        let mut repeat = BindingRepeat::new(REPEAT);
        repeat.start(held(30));
        let (revision, delay) = scheduled(&mut repeat);
        assert_eq!(delay, REPEAT.delay);
        let (fired, interval) = repeat.tick(revision).expect("a live registration ticks");
        assert_eq!(fired, held(30));
        assert_eq!(interval, Duration::from_millis(40));
    }

    #[test]
    fn a_zero_rate_never_arms() {
        let mut repeat = BindingRepeat::new(KeyRepeat {
            interval: None,
            ..REPEAT
        });
        repeat.start(held(30));
        assert!(repeat.held().is_none());
        assert!(matches!(
            repeat.take_update(),
            BindingRepeatTimerUpdate::Unchanged
        ));
    }

    #[test]
    fn changing_the_keyboard_repeat_ends_a_live_repeat() {
        let mut repeat = BindingRepeat::new(REPEAT);
        repeat.start(held(30));
        let (revision, _) = scheduled(&mut repeat);
        repeat.replace_key_repeat(REPEAT);
        assert!(
            repeat.tick(revision).is_some(),
            "an unchanged value is not a change"
        );
        repeat.replace_key_repeat(KeyRepeat {
            delay: Duration::from_millis(500),
            ..REPEAT
        });
        assert!(repeat.tick(revision).is_none());
        assert!(matches!(
            repeat.take_update(),
            BindingRepeatTimerUpdate::Cancel
        ));
    }
}
