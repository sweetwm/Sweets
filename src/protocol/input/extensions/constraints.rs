use smithay::{
    input::pointer::PointerHandle,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point},
    wayland::pointer_constraints::{
        PointerConstraint, PointerConstraintsHandler, with_pointer_constraint,
    },
};

use super::ActiveConstraint;
use crate::protocol::State;

impl State {
    pub(in crate::protocol) fn refresh_pointer_constraint(&mut self, time: u32) {
        if self.pointer_extensions.reconciling {
            return;
        }
        self.pointer_extensions.reconciling = true;

        let pointer = self.pointer();
        let focused = pointer.current_focus();
        let current = self.input.pointer_location;
        let active = self.pointer_extensions.active_constraint.clone();
        let active_is_valid = active.as_ref().is_some_and(|active| {
            focused
                .as_ref()
                .and_then(|focus| focus.wl_surface_owned())
                .as_ref()
                == Some(&active.surface)
                && with_pointer_constraint(&active.surface, &pointer, |constraint| {
                    constraint.is_some_and(|constraint| {
                        constraint.is_active()
                            && constraint.region().is_none_or(|region| {
                                region.contains((current - active.origin).to_i32_round())
                            })
                    })
                })
        });

        if active.is_some() && !active_is_valid {
            self.deactivate_pointer_constraint_inner(time, true);
        }

        if self.pointer_extensions.suspensions.is_active()
            && self.pointer_extensions.active_constraint.is_none()
            && let Some(surface) = pointer
                .current_focus()
                .and_then(|focus| focus.wl_surface_owned())
            && let Some((focus_id, origin)) = self.input.pointer_focus.as_ref()
            && *focus_id == surface.id()
        {
            let eligible = with_pointer_constraint(&surface, &pointer, |constraint| {
                let Some(constraint) = constraint else {
                    return false;
                };
                if constraint.is_active()
                    || constraint.region().is_none_or(|region| {
                        region.contains((self.input.pointer_location - *origin).to_i32_round())
                    })
                {
                    constraint.activate();
                    true
                } else {
                    false
                }
            });
            if eligible {
                self.pointer_extensions.active_constraint = Some(ActiveConstraint {
                    surface,
                    origin: *origin,
                    cursor_hint: None,
                });
            }
        }

        self.pointer_extensions.reconciling = false;
    }

    pub(in crate::protocol) fn pointer_constraint_blocks(
        &mut self,
        candidate: Point<f64, Logical>,
        time: u32,
    ) -> bool {
        self.refresh_pointer_constraint(time);
        let Some(active) = self.pointer_extensions.active_constraint.clone() else {
            return false;
        };
        let pointer = self.pointer();
        with_pointer_constraint(&active.surface, &pointer, |constraint| {
            let Some(constraint) = constraint.filter(|constraint| constraint.is_active()) else {
                return false;
            };
            match &*constraint {
                PointerConstraint::Locked(_) => true,
                PointerConstraint::Confined(_) => {
                    let stays_on_surface = self
                        .surface_under(candidate)
                        .and_then(|target| target.surface)
                        .is_some_and(|surface| surface == active.surface);
                    !stays_on_surface
                        || constraint.region().is_some_and(|region| {
                            !region.contains((candidate - active.origin).to_i32_round())
                        })
                }
            }
        })
    }

    pub(in crate::protocol) fn deactivate_pointer_constraint(
        &mut self,
        time: u32,
        apply_hint: bool,
    ) {
        if self.pointer_extensions.reconciling {
            self.deactivate_pointer_constraint_inner(time, apply_hint);
            return;
        }
        self.pointer_extensions.reconciling = true;
        self.deactivate_pointer_constraint_inner(time, apply_hint);
        self.pointer_extensions.reconciling = false;
    }

    fn deactivate_pointer_constraint_inner(&mut self, time: u32, apply_hint: bool) {
        let Some(active) = self.pointer_extensions.active_constraint.take() else {
            return;
        };
        let pointer = self.pointer();
        with_pointer_constraint(&active.surface, &pointer, |constraint| {
            if let Some(constraint) = constraint.filter(|constraint| constraint.is_active()) {
                // Smithay calls `remove_constraint` synchronously from this
                // deactivation. The active entry is already taken, so that
                // callback cannot apply the cursor hint a second time.
                constraint.deactivate(self, &active.surface, &pointer);
            }
        });
        if apply_hint && let Some(hint) = active.cursor_hint {
            self.move_pointer(active.origin + hint, time);
        }
    }
}

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, _surface: &WlSurface, _pointer: &PointerHandle<Self>) {
        self.repair_pointer();
        self.refresh_pointer_constraint(0);
    }

    fn remove_constraint(
        &mut self,
        surface: &WlSurface,
        _pointer: &PointerHandle<Self>,
        _constraint: Option<&PointerConstraint>,
    ) {
        if self
            .pointer_extensions
            .active_constraint
            .as_ref()
            .is_some_and(|active| active.surface == *surface)
        {
            self.deactivate_pointer_constraint_inner(0, true);
            self.repair_pointer();
        }
    }

    fn cursor_position_hint(
        &mut self,
        surface: &WlSurface,
        pointer: &PointerHandle<Self>,
        location: Point<f64, Logical>,
    ) {
        if !location.x.is_finite() || !location.y.is_finite() {
            return;
        }
        let valid = with_pointer_constraint(surface, pointer, |constraint| {
            constraint.is_some_and(|constraint| constraint.is_active())
        });
        if valid
            && let Some(active) = self
                .pointer_extensions
                .active_constraint
                .as_mut()
                .filter(|active| active.surface == *surface)
        {
            active.cursor_hint = Some(location);
        }
    }
}
