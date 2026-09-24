use std::sync::Mutex;

use smithay::input::keyboard::{Layout, Xkb};
use sweets_config::{CycleDirection, KeyboardLayoutTarget};
use tracing::debug;

use super::State;

/// what one keyboard_layout binding did to the seat's XKB group
enum Outcome {
    Selected { index: u32, name: String },
    SingleLayout,
    OutOfRange { requested: u8, layouts: usize },
}

impl State {
    pub(in crate::protocol) fn remember_current_keyboard_layout(&mut self) {
        if self.keyboard_track_layout != sweets_config::KeyboardTrackLayout::Window {
            return;
        }
        let current_focus = self.keyboard.current_focus();
        let Some(id) = current_focus
            .as_ref()
            .and_then(super::KeyboardFocusTarget::wl_surface_owned)
            .and_then(|surface| self.shell.keyboard_focus_view(&surface))
        else {
            return;
        };
        let (layout, _) = self.current_keyboard_layout();
        self.shell.remember_keyboard_layout(id, layout);
    }

    pub(in crate::protocol) fn current_keyboard_layout(&mut self) -> (u32, usize) {
        let keyboard = self.keyboard.clone();
        keyboard.with_xkb_state(self, |context| {
            with_xkb(context.xkb(), |xkb| {
                (xkb.active_layout().0, xkb.layouts().count())
            })
        })
    }

    pub(in crate::protocol) fn restore_keyboard_layout(&mut self, layout: u32) {
        let keyboard = self.keyboard.clone();
        keyboard.with_xkb_state(self, |mut context| {
            context.set_layout(Layout(layout));
        });
    }

    /// selects the active XKB group. The keymap is untouched, so this is not a
    /// keyboard reload: it moves the group later key presses are looked up in
    pub(crate) fn set_keyboard_layout(&mut self, target: KeyboardLayoutTarget) {
        let keyboard = self.keyboard.clone();
        let outcome = keyboard.with_xkb_state(self, |mut context| {
            let layouts = with_xkb(context.xkb(), |xkb| xkb.layouts().count());
            if layouts < 2 {
                return Outcome::SingleLayout;
            }
            match target {
                KeyboardLayoutTarget::Cycle(CycleDirection::Next) => context.cycle_next_layout(),
                KeyboardLayoutTarget::Cycle(CycleDirection::Previous) => {
                    context.cycle_prev_layout();
                }
                KeyboardLayoutTarget::Index(requested) => {
                    let index = usize::from(requested);
                    if index > layouts {
                        return Outcome::OutOfRange { requested, layouts };
                    }
                    // the configured index is one-based, the XKB group is not
                    context.set_layout(Layout(u32::from(requested) - 1));
                }
            }
            with_xkb(context.xkb(), |xkb| {
                let active = xkb.active_layout();
                Outcome::Selected {
                    index: active.0 + 1,
                    name: xkb.layout_name(active).to_owned(),
                }
            })
        });
        match outcome {
            Outcome::Selected { index, name } => {
                debug!(index, layout = %name, "selected a keyboard layout");
            }
            Outcome::SingleLayout => {
                debug!("keyboard_layout did nothing: the keymap holds one layout");
            }
            Outcome::OutOfRange { requested, layouts } => {
                debug!(
                    requested,
                    layouts, "keyboard_layout did nothing: no layout at that index"
                );
            }
        }
    }
}

/// XkbContext::set_layout takes the same lock, so every read here has to
/// release it before the caller can select anything
fn with_xkb<T>(xkb: &Mutex<Xkb>, read: impl FnOnce(&Xkb) -> T) -> T {
    match xkb.lock() {
        Ok(xkb) => read(&xkb),
        Err(poisoned) => read(&poisoned.into_inner()),
    }
}
