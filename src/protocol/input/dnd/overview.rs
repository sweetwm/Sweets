use std::time::{Duration, Instant};

use smithay::{
    input::dnd::DnDGrab,
    reexports::wayland_server::protocol::{wl_data_source::WlDataSource, wl_surface::WlSurface},
    utils::Serial,
};

use super::{DndOwner, State};
use crate::protocol::KeyboardFocusTarget;
use crate::shell::overview::OverviewHit;

#[derive(Default)]
pub(super) struct DndOverview {
    generation: u64,
    pending: Option<(OverviewHit, Instant)>,
}

impl State {
    pub(in crate::protocol) fn overview_dnd_allowed(&self) -> bool {
        !self.is_session_locked()
            && self.capture_authorized()
            && !self.keyboard.is_grabbed()
            && self.keyboard.current_focus().is_none_or(|focus| {
                focus
                    .wl_surface_owned()
                    .is_none_or(|surface| !self.layers.is_layer_root(&surface))
            })
            && self
                .dnd
                .owner
                .as_ref()
                .is_some_and(|owner| !owner.disconnected() && !matches!(owner, DndOwner::External))
            && self.strip_dnd_grab().is_some()
            && self
                .pointer
                .with_grab(|_, grab| {
                    grab.as_any()
                        .is::<DnDGrab<Self, WlDataSource, KeyboardFocusTarget>>()
                        || grab
                            .as_any()
                            .is::<DnDGrab<Self, WlSurface, KeyboardFocusTarget>>()
                })
                .unwrap_or(false)
    }

    pub(crate) fn cancel_dnd_overview(&mut self) {
        if self.dnd.overview.pending.take().is_some() {
            tracing::debug!("data drag Overview dwell cancelled");
        }
        self.shell.set_overview_data_drag(false);
    }

    pub(crate) fn refresh_dnd_overview(&mut self) {
        let allowed = self.overview_dnd_allowed();
        self.shell
            .set_overview_data_drag(allowed && self.overview_open());
        let target = (allowed && self.surface_under(self.input.pointer_location).is_none())
            .then(|| {
                self.shell
                    .overview_data_drag_target(self.input.pointer_location)
            })
            .flatten();
        if self.dnd.overview.pending.as_ref().map(|(hit, _)| hit) == target.as_ref() {
            return;
        }
        if self.dnd.overview.pending.take().is_some() {
            tracing::debug!("data drag Overview dwell cancelled");
        }
        if let Some(target) = target {
            let dwell = &mut self.dnd.overview;
            dwell.generation = dwell.generation.wrapping_add(1);
            tracing::debug!(
                output = target.output_name,
                workspace = target.workspace.number(),
                "data drag Overview dwell armed"
            );
            dwell.pending = Some((target, Instant::now() + Duration::from_millis(750)));
        }
    }

    pub(crate) fn dnd_overview_deadline(&self) -> Option<(Serial, u64, Instant)> {
        Some((
            self.dnd.serial?,
            self.dnd.overview.generation,
            self.dnd.overview.pending.as_ref()?.1,
        ))
    }

    pub(crate) fn handle_dnd_overview_timeout(&mut self, serial: Serial, generation: u64) {
        self.refresh_dnd_overview();
        if self.dnd.serial != Some(serial) || self.dnd.overview.generation != generation {
            return;
        }
        let Some((target, deadline)) = self.dnd.overview.pending.as_ref() else {
            return;
        };
        if Instant::now() < *deadline {
            return;
        }
        let target = target.clone();
        self.cancel_dnd_overview();
        // select through shell policy without cancelling or replacing Smithay's data grab
        let change = self.shell.focus_output_named(&target.output_name);
        self.apply_keyboard_focus(change);
        self.switch_workspace(target.workspace);
        tracing::debug!(
            output = target.output_name,
            workspace = target.workspace.number(),
            "data drag Overview dwell selected workspace"
        );
        self.toggle_overview(None);
    }
}
