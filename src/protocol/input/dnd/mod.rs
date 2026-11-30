use smithay::backend::input::InputTime;

use std::any::Any;

use smithay::{
    input::{
        Seat,
        dnd::{DnDGrab, DndGrabHandler, DndTarget, GrabType, Source},
        pointer::Focus,
    },
    reexports::wayland_server::{
        Resource,
        protocol::{
            wl_data_device_manager::DndAction as WlDndAction, wl_data_source::WlDataSource,
            wl_surface::WlSurface,
        },
    },
    utils::{IsAlive, Logical, Point, SERIAL_COUNTER, Serial},
};
use tracing::{debug, trace};

use super::State;
use super::pointer_extensions::PointerSuspension;

mod icon;
mod overview;

pub(in crate::protocol) struct DndState {
    pub(in crate::protocol) active: bool,
    owner: Option<DndOwner>,
    icon: Option<DndIcon>,
    serial: Option<Serial>,
    chosen_action: WlDndAction,
    pointer_repair_pending: bool,
    overview: overview::DndOverview,
}

impl Default for DndState {
    fn default() -> Self {
        Self {
            active: false,
            owner: None,
            icon: None,
            serial: None,
            chosen_action: WlDndAction::None,
            pointer_repair_pending: false,
            overview: Default::default(),
        }
    }
}

enum DndOwner {
    DataSource(WlDataSource),
    Surface(WlSurface),
    External,
}

impl DndOwner {
    fn from_source<S: Source>(source: &S) -> Self {
        let source = source as &dyn Any;
        source
            .downcast_ref::<WlDataSource>()
            .cloned()
            .map(Self::DataSource)
            .or_else(|| {
                source
                    .downcast_ref::<WlSurface>()
                    .cloned()
                    .map(Self::Surface)
            })
            .unwrap_or(Self::External)
    }

    fn disconnected(&self) -> bool {
        match self {
            Self::DataSource(source) => !IsAlive::alive(source),
            Self::Surface(surface) => !IsAlive::alive(surface),
            Self::External => false,
        }
    }
}

struct DndIcon {
    surface: WlSurface,
    offset: Point<i32, Logical>,
}

impl State {
    pub(in crate::protocol) fn strip_dnd_grab(&self) -> Option<Serial> {
        self.dnd
            .serial
            .filter(|serial| self.dnd.active && self.pointer.has_grab(*serial))
    }

    pub(crate) fn cancel_x11_dnd_interaction(&mut self) {
        let x11_focused = self
            .pointer
            .current_focus()
            .and_then(|focus| focus.xwm_id())
            .is_some();
        if x11_focused {
            self.cancel_dnd_grab();
        }
    }

    pub(in crate::protocol) fn start_dnd<S: Source>(
        &mut self,
        source: S,
        icon: Option<WlSurface>,
        seat: Seat<Self>,
        serial: Serial,
        grab_type: GrabType,
    ) {
        if self.is_session_locked() {
            source.cancel();
            debug!(?serial, "denied drag-and-drop while the session is locked");
            return;
        }
        if grab_type == GrabType::Touch {
            source.cancel();
            debug!(?serial, "denied touch drag-and-drop without a touch device");
            return;
        }

        let Some(pointer) = seat.get_pointer() else {
            source.cancel();
            debug!(?serial, "denied drag-and-drop without a pointer");
            return;
        };
        let Some(start_data) = pointer
            .grab_start_data()
            .filter(|_| pointer.has_grab(serial) && !self.strip_pan_active())
        else {
            source.cancel();
            debug!(
                ?serial,
                "denied drag-and-drop without the matching implicit pointer grab"
            );
            return;
        };

        let owner = DndOwner::from_source(&source);
        self.cancel_dnd_grab();
        self.suspend_pointer_interactions(PointerSuspension::Grab, InputTime::now());
        self.dnd = DndState {
            active: true,
            owner: Some(owner),
            icon: icon.map(|surface| DndIcon {
                surface,
                offset: Point::from((0, 0)),
            }),
            serial: Some(serial),
            chosen_action: WlDndAction::None,
            pointer_repair_pending: false,
            overview: Default::default(),
        };
        self.sync_dnd_icon_state();
        self.redraw_requested = true;

        let metadata = source.metadata();
        let grab = DnDGrab::new_pointer(&self.display_handle, start_data, source, seat);
        pointer.set_grab(self, grab, serial, Focus::Keep);
        debug!(
            ?serial,
            mime_types = ?metadata.as_ref().map(|metadata| &metadata.mime_types),
            actions = ?metadata.as_ref().map(|metadata| &metadata.dnd_actions),
            has_icon = self.dnd.icon.is_some(),
            "started pointer drag-and-drop"
        );
    }

    fn finish_dnd(
        &mut self,
        target: Option<&WlSurface>,
        location: Point<f64, Logical>,
        reason: &'static str,
        validated: Option<bool>,
    ) {
        if !self.dnd.active {
            return;
        }

        self.clear_drag_scroll();
        self.cancel_dnd_overview();
        self.cancel_hot_corner_dwell();
        let serial = self.dnd.serial;
        let action = self.dnd.chosen_action;
        self.clear_dnd_icon_outputs();
        self.dnd = DndState {
            pointer_repair_pending: true,
            ..DndState::default()
        };
        self.redraw_requested = true;
        debug!(
            ?serial,
            ?action,
            reason,
            ?validated,
            target = ?target.map(Resource::id),
            x = location.x,
            y = location.y,
            "finished pointer drag-and-drop"
        );
    }

    pub(crate) fn cancel_dnd_grab(&mut self) {
        if !self.dnd.active {
            return;
        }
        let pointer = self.pointer.clone();
        pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), InputTime::now());
        if self.dnd.active {
            self.finish_dnd(None, self.input.pointer_location, "cancelled", None);
        }
        self.finish_dnd_pointer_repair(self.input.pointer_time());
    }

    pub(crate) fn cancel_dnd_grab_for_dead_owner(&mut self) {
        let owner_dead =
            self.dnd.active && self.dnd.owner.as_ref().is_some_and(DndOwner::disconnected);
        if owner_dead {
            debug!(
                serial = ?self.dnd.serial,
                "cancelled drag-and-drop after its source client disconnected"
            );
            self.cancel_dnd_grab();
        }
    }

    pub(in crate::protocol) fn finish_dnd_pointer_repair(&mut self, time: InputTime) {
        if std::mem::take(&mut self.dnd.pointer_repair_pending) {
            self.update_pointer_focus(time);
            self.resume_pointer_interactions(PointerSuspension::Grab, time);
            self.redraw_requested = true;
        }
    }

    pub(in crate::protocol) fn record_dnd_action(&mut self, action: WlDndAction) {
        self.dnd.chosen_action = action;
    }
}

impl DndGrabHandler for State {
    fn dropped(
        &mut self,
        target: Option<DndTarget<'_, Self>>,
        validated: bool,
        _seat: Seat<Self>,
        location: Point<f64, Logical>,
    ) {
        if !self.dnd.active {
            trace!(
                validated,
                x = location.x,
                y = location.y,
                "finished X11-origin XDND drop"
            );
            return;
        }
        let target = target
            .map(DndTarget::into_inner)
            .and_then(|target| target.wl_surface_owned());
        trace!(?validated, target = ?target.as_ref().map(Resource::id), "drag-and-drop drop");
        self.finish_dnd(target.as_ref(), location, "dropped", Some(validated));

        if validated
            && let Some(target) = target.as_ref()
            && let Some(pointer_target) = self.surface_under(location)
            && pointer_target.surface.as_ref() == Some(target)
        {
            let change = if self.layers.is_layer_root(&pointer_target.focus_surface) {
                self.layers.focus_on_click(&pointer_target.focus_surface);
                None
            } else {
                self.layers.clear_on_demand_focus();
                self.shell.focus_toplevel(&pointer_target.focus_surface)
            };
            self.apply_keyboard_focus(change);
        }
    }

    fn cancelled(&mut self, _seat: Seat<Self>, location: Point<f64, Logical>) {
        if !self.dnd.active {
            trace!(
                x = location.x,
                y = location.y,
                "cancelled X11-origin XDND grab"
            );
            return;
        }
        trace!("drag-and-drop cancelled");
        self.finish_dnd(None, location, "cancelled", None);
    }
}

pub(in crate::protocol) fn choose_dnd_action(
    available: WlDndAction,
    preferred: WlDndAction,
) -> WlDndAction {
    for action in [WlDndAction::Move, WlDndAction::Copy, WlDndAction::Ask] {
        if preferred.contains(action) && available.contains(action) {
            return action;
        }
    }
    [WlDndAction::Move, WlDndAction::Copy, WlDndAction::Ask]
        .into_iter()
        .find(|action| available.contains(*action))
        .unwrap_or(WlDndAction::None)
}

#[cfg(test)]
mod tests;
