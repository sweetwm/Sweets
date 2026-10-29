use std::sync::Mutex;

use smithay::input::keyboard::{Layout, Xkb};
use sweets_config::{CycleDirection, KeyboardLayoutTarget};
use tracing::debug;

use super::State;

/// Result of selecting a seat XKB group.
enum Outcome {
    Selected {
        index: u32,
        name: String,
        changed: bool,
    },
    SingleLayout,
    OutOfRange {
        requested: u8,
        layouts: usize,
    },
}

/// The requested position is absent from the compiled seat keymap.
#[derive(Debug)]
pub(crate) struct InvalidKeyboardLayout;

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

    /// Selects the seat group without recompiling its keymap; returns whether it changed.
    pub(crate) fn set_keyboard_layout(
        &mut self,
        target: KeyboardLayoutTarget,
    ) -> Result<bool, InvalidKeyboardLayout> {
        let keyboard = self.keyboard.clone();
        let outcome = keyboard.with_xkb_state(self, |mut context| {
            let (before, layouts) = with_xkb(context.xkb(), |xkb| {
                (xkb.active_layout(), xkb.layouts().count())
            });
            if let KeyboardLayoutTarget::Index(requested) = target {
                if requested == 0 || usize::from(requested) > layouts {
                    return Outcome::OutOfRange { requested, layouts };
                }
            }
            if layouts < 2 {
                return Outcome::SingleLayout;
            }
            match target {
                KeyboardLayoutTarget::Cycle(CycleDirection::Next) => context.cycle_next_layout(),
                KeyboardLayoutTarget::Cycle(CycleDirection::Previous) => {
                    context.cycle_prev_layout();
                }
                KeyboardLayoutTarget::Index(requested) => {
                    // Lua indices are one-based; the seat's XKB group is zero-based.
                    let selected = Layout(u32::from(requested) - 1);
                    if selected != before {
                        context.set_layout(selected);
                    }
                }
            }
            with_xkb(context.xkb(), |xkb| {
                let active = xkb.active_layout();
                Outcome::Selected {
                    index: active.0 + 1,
                    changed: active != before,
                    name: xkb.layout_name(active).to_owned(),
                }
            })
        });
        match outcome {
            Outcome::Selected {
                index,
                name,
                changed,
            } => {
                debug!(index, layout = %name, changed, "selected a keyboard layout");
                Ok(changed)
            }
            Outcome::SingleLayout => {
                debug!("keyboard_layout did nothing: the keymap holds one layout");
                Ok(false)
            }
            Outcome::OutOfRange { requested, layouts } => {
                debug!(
                    requested,
                    layouts, "keyboard_layout did nothing: no layout at that index"
                );
                Err(InvalidKeyboardLayout)
            }
        }
    }
}

// Selecting a layout takes this same non-reentrant lock.
fn with_xkb<T>(xkb: &Mutex<Xkb>, read: impl FnOnce(&Xkb) -> T) -> T {
    match xkb.lock() {
        Ok(xkb) => read(&xkb),
        Err(poisoned) => read(&poisoned.into_inner()),
    }
}
