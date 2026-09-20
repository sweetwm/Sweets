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
