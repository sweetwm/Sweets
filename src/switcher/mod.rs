//! the held-modifier recent-windows switcher

use std::time::Instant;

use sweets_config::{BindingModifiers, RecentWindowsConfig};
use tracing::debug;

use crate::desktop::{CycleDirection, ViewId};

mod entry;

pub(crate) use entry::SwitcherEntry;

/// why a switcher stopped without the user releasing the modifiers
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SwitcherCancel {
    SessionLock,
    SessionDeactivated,
    PointerGrab,
    ShortcutsInhibited,
    KeyboardGrab,
    Overview,
    BindingMode,
    ConfigReload,
    User,
    /// every window it listed has gone
    Empty,
}

impl SwitcherCancel {
    const fn reason(self) -> &'static str {
        match self {
            Self::SessionLock => "session lock",
            Self::SessionDeactivated => "session deactivated",
            Self::PointerGrab => "pointer grab",
            Self::ShortcutsInhibited => "shortcuts inhibited",
            Self::KeyboardGrab => "keyboard grab",
            Self::Overview => "Overview",
            Self::BindingMode => "binding mode change",
            Self::ConfigReload => "configuration reload",
            Self::User => "Escape",
            Self::Empty => "no window left to select",
        }
    }
}

/// what one `recent_next` or `recent_previous` asked for
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SwitcherStep {
    Selected(ViewId),
    Committed(ViewId),
    Refused,
}

/// one open switcher
struct OpenSwitcher {
    hold: BindingModifiers,
    entries: Vec<SwitcherEntry>,
    index: usize,
    reveal_at: Instant,
    revealed: bool,
}

/// the switcher's whole state
pub(crate) struct RecentSwitcher {
    config: RecentWindowsConfig,
    open: Option<OpenSwitcher>,
}

impl RecentSwitcher {
    pub(crate) fn new(config: RecentWindowsConfig) -> Self {
        Self { config, open: None }
    }

    pub(crate) fn config(&self) -> &RecentWindowsConfig {
        &self.config
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// held selection, including before the panel's reveal delay expires
    pub(crate) fn selected(&self) -> Option<ViewId> {
        let open = self.open.as_ref()?;
        open.entries.get(open.index).map(SwitcherEntry::id)
    }

    /// the rows the overlay draws, and which of them is selected
    pub(crate) fn content(&self) -> Option<(&[SwitcherEntry], usize)> {
        let open = self.open.as_ref()?;
        open.revealed
            .then_some((open.entries.as_slice(), open.index))
    }

    pub(crate) fn replace_config(&mut self, config: &RecentWindowsConfig) -> bool {
        if &self.config == config {
            return false;
        }
        self.config = config.clone();
        true
    }

    /// opens the switcher, or moves the selection when it is already open
    pub(crate) fn advance(
        &mut self,
        direction: CycleDirection,
        entries: Vec<SwitcherEntry>,
        hold: BindingModifiers,
        now: Instant,
    ) -> SwitcherStep {
        if let Some(open) = self.open.as_mut() {
            if open.entries.len() < 2 {
                return SwitcherStep::Refused;
            }
            open.index = step(open.index, open.entries.len(), direction);
            let selected = open.entries[open.index].id();
            return SwitcherStep::Selected(selected);
        }
        if entries.len() < 2 {
            return SwitcherStep::Refused;
        }
        let index = step(0, entries.len(), direction);
        let selected = entries[index].id();
        if hold.is_empty() {
            // nothing to hold, so the walk cannot continue: this is a one-shot
            // cycle rather than a switcher that opens and never closes
            debug!(
                window = selected.number(),
                "committed a recent-windows step bound without a modifier to hold"
            );
            return SwitcherStep::Committed(selected);
        }
        self.open = Some(OpenSwitcher {
            hold,
            entries,
            index,
            reveal_at: now + self.config.open_delay(),
            revealed: false,
        });
        debug!(
            window = selected.number(),
            windows = self.open.as_ref().map_or(0, |open| open.entries.len()),
            "opened the recent-windows switcher"
        );
        SwitcherStep::Selected(selected)
    }

    /// whether the modifiers that opened the switcher have all been released
    pub(crate) fn hold_released(&self, held: BindingModifiers) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| !open.hold.intersects(held))
    }

    /// when the overlay may first be drawn, while it is still held back
    pub(crate) fn reveal_deadline(&self) -> Option<Instant> {
        self.open
            .as_ref()
            .filter(|open| !open.revealed)
            .map(|open| open.reveal_at)
    }

    /// draws the overlay once its delay has passed. Returns whether the display
    /// changed and therefore owes a redraw
    pub(crate) fn reveal(&mut self, now: Instant) -> bool {
        let Some(open) = self.open.as_mut() else {
            return false;
        };
        if open.revealed || now < open.reveal_at {
            return false;
        }
        open.revealed = true;
        true
    }

    /// drops a window that disappeared while the switcher was showing it
    pub(crate) fn forget_view(&mut self, id: ViewId) -> bool {
        let Some(open) = self.open.as_mut() else {
            return false;
        };
        let Some(position) = open.entries.iter().position(|entry| entry.id() == id) else {
            return false;
        };
        open.entries.remove(position);
        if open.entries.is_empty() {
            return true;
        }
        if position < open.index || open.index >= open.entries.len() {
            open.index = open.index.saturating_sub(1).min(open.entries.len() - 1);
        }
        true
    }

    /// windows it is offering that have left the desktop
    pub(crate) fn stale_views(&self, live: impl Fn(ViewId) -> bool) -> Vec<ViewId> {
        self.open
            .iter()
            .flat_map(|open| open.entries.iter())
            .map(SwitcherEntry::id)
            .filter(|id| !live(*id))
            .collect()
    }

    /// whether the switcher has run out of windows to offer
    pub(crate) fn is_exhausted(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.entries.is_empty())
    }

    /// closes on the modifier release. Returns the selection to focus, and
    /// whether the overlay had been drawn
    pub(crate) fn commit(&mut self) -> Option<(Option<ViewId>, bool)> {
        let open = self.open.take()?;
        let selected = open.entries.get(open.index).map(SwitcherEntry::id);
        debug!(
            window = selected.map(ViewId::number),
            drawn = open.revealed,
            "committed the recent-windows switcher"
        );
        Some((selected, open.revealed))
    }

    pub(crate) fn cancel(&mut self, reason: SwitcherCancel) -> bool {
        let Some(open) = self.open.take() else {
            return false;
        };
        debug!(
            reason = reason.reason(),
            drawn = open.revealed,
            "cancelled the recent-windows switcher"
        );
        open.revealed
    }
}

fn step(index: usize, len: usize, direction: CycleDirection) -> usize {
    debug_assert!(len > 0);
    match direction {
        CycleDirection::Next => (index + 1) % len,
        CycleDirection::Previous => (index + len - 1) % len,
    }
}

#[cfg(test)]
mod tests {
    use std::{
        path::Path,
        time::{Duration, Instant},
    };

    use sweets_config::{BindingModifiers, RecentWindowsConfig};

    use super::{RecentSwitcher, SwitcherCancel, SwitcherEntry, SwitcherStep};
    use crate::desktop::{CycleDirection, ViewId};

    const ALT: BindingModifiers = BindingModifiers::new(false, false, true, false);
    const ALT_SHIFT: BindingModifiers = BindingModifiers::new(false, true, true, false);
    const NONE: BindingModifiers = BindingModifiers::new(false, false, false, false);

    fn config(source: &str) -> RecentWindowsConfig {
        sweets_config::load_source(Path::new("/test/sweets.lua"), source.as_bytes())
            .expect("test switcher configuration should load")
            .recent_windows()
            .clone()
    }

    fn entries(count: u64) -> Vec<SwitcherEntry> {
        (0..count)
            .map(|number| {
                SwitcherEntry::new(ViewId::for_test(number), Some("window"), Some("app"), None)
            })
            .collect()
    }

    fn view(number: u64) -> ViewId {
        ViewId::for_test(number)
    }

    #[test]
    fn a_walk_continues_while_one_opening_modifier_is_held() {
        let mut switcher = RecentSwitcher::new(config("sweets.recent_windows({ open_delay = 0 })"));
        let now = Instant::now();

        // the focused window leads the order, so one step is the runner-up
        assert_eq!(
            switcher.advance(CycleDirection::Next, entries(3), ALT_SHIFT, now),
            SwitcherStep::Selected(view(1))
        );
        assert_eq!(
            switcher.advance(CycleDirection::Next, Vec::new(), ALT_SHIFT, now),
            SwitcherStep::Selected(view(2))
        );
        // releasing the shift of `Alt+Shift+Tab` must not end an `Alt` walk
        assert!(!switcher.hold_released(ALT));
        assert_eq!(
            switcher.advance(CycleDirection::Previous, Vec::new(), ALT, now),
            SwitcherStep::Selected(view(1))
        );

        assert!(switcher.hold_released(NONE));
        assert_eq!(switcher.commit(), Some((Some(view(1)), false)));
        assert!(!switcher.is_open());
    }

    #[test]
    fn a_binding_with_no_modifier_to_hold_commits_in_one_step() {
        let mut switcher = RecentSwitcher::new(RecentWindowsConfig::default());

        assert_eq!(
            switcher.advance(CycleDirection::Next, entries(3), NONE, Instant::now()),
            SwitcherStep::Committed(view(1))
        );
        assert!(!switcher.is_open());
    }

    #[test]
    fn a_single_window_has_nothing_to_switch_to() {
        let mut switcher = RecentSwitcher::new(RecentWindowsConfig::default());

        assert_eq!(
            switcher.advance(CycleDirection::Next, entries(1), ALT, Instant::now()),
            SwitcherStep::Refused
        );
        assert!(!switcher.is_open());
    }

    #[test]
    fn the_overlay_is_held_back_until_its_delay_and_a_quick_tap_never_draws_it() {
        let mut switcher =
            RecentSwitcher::new(config("sweets.recent_windows({ open_delay = 200 })"));
        let now = Instant::now();
        switcher.advance(CycleDirection::Next, entries(3), ALT, now);

        assert!(switcher.content().is_none());
        assert_eq!(switcher.selected(), Some(view(1)));
        assert!(!switcher.reveal(now + Duration::from_millis(100)));
        assert!(switcher.content().is_none());
        // a commit before the delay reports that it was never drawn, which is
        // the common path rather than an exception
        assert_eq!(switcher.commit(), Some((Some(view(1)), false)));

        switcher.advance(CycleDirection::Next, entries(3), ALT, now);
        assert!(switcher.reveal(now + Duration::from_millis(200)));
        assert!(!switcher.reveal(now + Duration::from_millis(400)));
        let (rows, selected) = switcher.content().expect("a revealed switcher draws rows");
        assert_eq!(rows.len(), 3);
        assert_eq!(selected, 1);
        assert_eq!(switcher.commit(), Some((Some(view(1)), true)));
    }

    #[test]
    fn a_window_that_disappears_is_dropped_without_moving_the_selection() {
        let mut switcher = RecentSwitcher::new(config("sweets.recent_windows({ open_delay = 0 })"));
        let now = Instant::now();
        switcher.advance(CycleDirection::Next, entries(3), ALT, now);
        switcher.advance(CycleDirection::Next, Vec::new(), ALT, now);
        assert_eq!(switcher.stale_views(|id| id != view(0)), vec![view(0)]);

        // the window ahead of the selection goes, so the index follows it back
        // and the selection stays on the same window
        assert!(switcher.forget_view(view(0)));
        assert_eq!(switcher.selected(), Some(view(2)));
        assert_eq!(switcher.commit(), Some((Some(view(2)), false)));

        switcher.advance(CycleDirection::Next, entries(2), ALT, now);
        assert!(switcher.forget_view(view(1)));
        assert!(!switcher.is_exhausted());
        assert!(switcher.forget_view(view(0)));
        assert!(switcher.is_exhausted());
        assert_eq!(switcher.selected(), None);
        assert!(!switcher.cancel(SwitcherCancel::Empty));
        assert!(!switcher.is_open());
    }
}
