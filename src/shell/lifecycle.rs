use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point},
    wayland::{
        compositor::{get_parent, is_sync_subsurface},
        shell::xdg::{PopupSurface, ToplevelSurface},
    },
};
use tracing::{debug, error, info, trace};

use crate::desktop::ViewId;

use super::{ShellState, SurfaceTransition, View};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ToplevelMapKind {
    Initial,
    Remap,
}

pub(crate) struct MappedToplevel {
    pub(crate) surface: WlSurface,
    pub(crate) kind: ToplevelMapKind,
    pub(crate) dialog_like: bool,
    pub(crate) x11_activation: Option<super::X11OpeningActivation>,
    pub(super) keep_selection: bool,
}

impl ShellState {
    pub(super) fn begin_close_reflow(
        &mut self,
        id: ViewId,
        pointer: Option<Point<f64, Logical>>,
    ) -> bool {
        if !self.desktop.begin_close_reflow(id) {
            return false;
        }
        let successor = pointer
            .and_then(|point| self.close_reflow_window_under(point))
            .filter(|view| self.accepts_pointer_focus_on_close(id, view))
            .map(View::id);
        if pointer.is_some() && successor.is_none() {
            debug!(
                ?id,
                "declined pointer focus on close without an eligible window"
            );
        }
        self.desktop.prepare_close_focus(id, successor);
        true
    }

    fn accepts_pointer_focus_on_close(&self, closing: ViewId, view: &View) -> bool {
        let id = view.id();
        let surface = view.root_surface();
        surface.is_alive()
            && self.desktop.workspace_for_view(id) == self.desktop.workspace_for_view(closing)
            && self.focus_on_hover_allowed(surface)
            && view.x11_surface().is_none_or(|surface| {
                super::x11::X11FocusIntent::from_icccm(surface.input_model(), surface.window_type())
                    .accepts_automatic_focus()
            })
    }

    pub(crate) fn add_toplevel(&mut self, surface: ToplevelSurface) {
        let parent = View::xdg_parent_surface(&surface);
        let floating = parent.is_some();
        let parent_workspace = parent.as_ref().and_then(|parent| {
            self.views
                .iter()
                .find(|view| view.root_surface() == parent)
                .and_then(|view| self.desktop.workspace_for_view(view.id()))
        });
        let id = match parent_workspace {
            Some(workspace) => self
                .desktop
                .create_view_on_workspace_ref(floating, workspace),
            None => self.desktop.create_view(floating),
        };
        let Some(id) = id else {
            error!(
                surface = ?surface.wl_surface().id(),
                "cannot allocate another stable XDG view identifier"
            );
            return;
        };

        let view = View::new_xdg(id, surface);
        info!(
            ?id,
            kind = view.kind().label(),
            surface = ?view.root_surface().id(),
            "created XDG toplevel"
        );
        self.views.push(view);
        if let Some(parent) = parent.and_then(|surface| self.view_id(&surface)) {
            self.desktop.set_view_parent(id, Some(parent));
        }
    }

    pub(crate) fn handle_commit(
        &mut self,
        surface: &WlSurface,
        pointer: Option<(f64, f64)>,
        allow_cover_exit: bool,
    ) -> SurfaceTransition {
        let Some(index) = self
            .views
            .iter()
            .position(|view| view.root_surface() == surface)
        else {
            self.refresh_subsurface_content(surface);
            return self
                .handle_popup_commit(surface)
                .map(|mapped| {
                    if mapped {
                        SurfaceTransition::PopupMapped
                    } else {
                        SurfaceTransition::PopupUnmapped
                    }
                })
                .unwrap_or(SurfaceTransition::None);
        };

        let id = self.views[index].id();
        let resolve_group = self.views[index].opening_decision().is_none();
        let was_mapped = self.desktop.is_mapped(id);
        let mut opening_geometry_changed = false;
        if !was_mapped {
            opening_geometry_changed = self
                .desktop
                .set_size_hints(id, self.views[index].opening_size_hints());
        }
        if self.views[index].opening_decision().is_none()
            && let Some(identity) = self.views[index].opening_identity()
        {
            let (mut decision, error) = self.opening_rules.resolve(identity);
            if let Some(launch) = self.views[index].pending_launch.take() {
                decision.launch = Some(launch.opening);
                decision.launch_workspace = super::spawn_origin::place_launch_workspace(
                    &mut self.desktop,
                    id,
                    launch,
                    &decision,
                    false,
                )
                .map(|(workspace, _)| workspace);
                if decision.launch_workspace.is_some() {
                    self.views[index].spawn_origin = None;
                }
            }
            self.apply_opening_decision(id, &mut decision, error, pointer);
            self.views[index].set_opening_decision(decision);
        }
        if let Some(identity) = self.views[index].refresh_initial_appearance_identity() {
            let appearance = self.appearance_rules.resolve(identity);
            self.views[index].set_appearance_decision(appearance);
            opening_geometry_changed |= self
                .desktop
                .set_rule_border_width(id, appearance.border_width());
            let visually_focused = self.visually_focused_view();
            let dim_state = self.dim_state_for(id, visually_focused);
            self.replace_presented_appearance_decision(
                id,
                appearance,
                self.view_opacity_target(&self.views[index], visually_focused),
                self.modal_dim_target(id, appearance.dim_value(dim_state)),
            );
        }
        if opening_geometry_changed
            && !self.views[index].has_mapped()
            && let Some(decision) = self.views[index].opening_decision()
        {
            self.desktop
                .apply_opening_geometry(id, &decision.effective_policy(), pointer);
            debug!(?id, target = ?self.desktop.initial_content_target(id),
                "reconciled opening geometry with current hints and borders");
        }
        if !was_mapped && self.views[index].spawn_origin.is_some() {
            // redeemed before the rules resolved, the configure below follows it
            let placement = self.apply_held_spawn_origin(index, pointer);
            debug!(
                ?id,
                placement = placement.as_str(),
                "applied a held spawn origin"
            );
        }
        let mut resolve_floating_placement = resolve_group;
        if !was_mapped {
            if resolve_group && let Some(decision) = self.views[index].opening_decision() {
                let target = self.resolve_tab_opening(id, decision);
                if let Some(decision) = self.views[index].opening_decision_mut() {
                    decision.group_target = target;
                }
            }
            let target = self.views[index]
                .opening_decision()
                .and_then(|decision| decision.group_target);
            self.desktop.stage_opening_group(id, target);
            let explicit_floating = self.views[index]
                .opening_decision()
                .and_then(|decision| decision.explicit_floating());
            if let Some(reason) = self
                .desktop
                .apply_size_hint_opening_policy(id, explicit_floating)
            {
                self.views[index].set_size_hint_floating_reason(reason);
                resolve_floating_placement = true;
                if resolve_group && let Some(decision) = self.views[index].opening_decision_mut() {
                    decision.group_target = None;
                    self.desktop.stage_opening_group(id, None);
                    debug!(?id, ?reason, "opening group refused by size hints");
                }
                debug!(
                    ?id,
                    ?reason,
                    "floated XDG toplevel whose initial size hints cannot satisfy its tile"
                );
            }
        }
        if resolve_floating_placement
            && !self.views[index].has_mapped()
            && !self.desktop.is_scratchpad(id)
            && self.views[index]
                .opening_decision()
                .is_some_and(|decision| decision.allows_cascade())
        {
            self.desktop.place_opening_floating(id);
        }
        if !was_mapped
            && self.views[index]
                .opening_decision()
                .is_some_and(|decision| decision.launch.is_some())
        {
            self.sync_toplevel_configure(id);
        }
        let initial_target = self.desktop.initial_content_target(id);
        let active = self.desktop.focused() == Some(id);
        let maximized = self.desktop.is_maximized(id);
        let fullscreen = self.desktop.is_fullscreen(id);
        let mapped =
            self.views[index].commit(was_mapped, initial_target, active, maximized, fullscreen);
        let committed_size = self.views[index].committed_size();

        match (was_mapped, mapped) {
            (false, true) => {
                let dialog_like = self.views[index]
                    .opening_decision()
                    .is_some_and(|decision| {
                        decision.identity().is_dialog() || decision.identity().is_transient()
                    });
                let kind = self.views[index].record_map();
                if kind == ToplevelMapKind::Initial {
                    debug!(
                        ?id,
                        app_id = self.views[index].appearance_identity().and_then(|identity| identity.app_id()),
                        opacity = self.views[index].appearance_decision().opacity(),
                        blur = ?self.views[index].appearance_decision().blur(),
                        "resolved initial view appearance"
                    );
                }
                self.capture_resize_presentation();
                self.desktop.prepare_scratchpad_map(id);
                let keep_selection = kind == ToplevelMapKind::Initial
                    && self.views[index]
                        .opening_decision()
                        .is_some_and(|decision| decision.launch_workspace.is_some())
                    && self.desktop.selected_workspace_id() != self.desktop.workspace_for_view(id);
                let focus_new = self.desktop.auto_focus_on_map(id)
                    && !keep_selection
                    && !self.desktop.hidden_special_contains(id)
                    && !self.desktop.hidden_scratchpad_contains(id);
                let cover_exit =
                    if allow_cover_exit && kind == ToplevelMapKind::Initial && !dialog_like {
                        self.exit_cover_on_open
                    } else {
                        sweets_config::ExitCoverOnOpen::default()
                    };
                self.desktop.map_view_with_policy(id, focus_new, cover_exit);
                if kind == ToplevelMapKind::Initial {
                    self.mark_initial_open_fade(id);
                }
                let explicit_size = self.desktop.is_scratchpad(id)
                    || self.views[index]
                        .opening_decision()
                        .is_some_and(|decision| decision.effective_policy().size().is_some());
                if kind != ToplevelMapKind::Initial || !explicit_size {
                    self.sync_floating_committed_size(id, committed_size);
                }
                if let (Some(outer), Some(content), Some(output_name)) = (
                    self.desktop.target(id),
                    self.desktop.content_target(id),
                    self.desktop.output_name_for_view(id).map(str::to_owned),
                ) && let Some(appearance) = self.current_presented_appearance(id, outer)
                {
                    let confined = self.desktop.presentation_is_output_confined(id);
                    self.set_presented_view(id, outer, content, output_name, confined, appearance);
                }
                self.stage_resize_transaction();
                self.sync_toplevel_configures();
                self.reconfigure_popups_for_output();
                info!(?id, surface = ?surface.id(), "mapped managed toplevel");
                SurfaceTransition::Mapped(MappedToplevel {
                    surface: surface.clone(),
                    kind,
                    dialog_like,
                    x11_activation: self.views[index].x11_opening_activation.take(),
                    keep_selection,
                })
            }
            (true, false) => {
                self.cancel_floating_resize(id);
                self.views[index].keep_awake = false;
                self.views[index].pending_open_fade = false;
                self.views[index].pending_restore_fade = false;
                self.views[index].pending_restore_barrier = None;
                self.views[index].open = None;
                self.close_minimize_presentation(id);
                self.remember_closing_geometry(id);
                self.desktop.unmap_view(id);
                self.forget_resize_view(id);
                self.sync_toplevel_configures();
                self.reconfigure_popups_for_output();
                info!(?id, surface = ?surface.id(), "unmapped managed toplevel");
                SurfaceTransition::Unmapped(surface.clone())
            }
            _ => {
                if mapped {
                    self.sync_floating_committed_size(id, committed_size);
                    self.handle_resize_applied_commit(id);
                }
                trace!(?id, surface = ?surface.id(), mapped, "committed managed toplevel");
                SurfaceTransition::None
            }
        }
    }

    fn refresh_subsurface_content(&mut self, surface: &WlSurface) {
        if is_sync_subsurface(surface) {
            return;
        }
        let Some(mut root) = get_parent(surface) else {
            return;
        };
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        if let Some(view) = self
            .views
            .iter_mut()
            .find(|view| view.root_surface() == &root)
        {
            view.mark_content_changed();
        }
    }

    pub(crate) fn remove_toplevel(
        &mut self,
        surface: &ToplevelSurface,
        close_pointer: Option<Point<f64, Logical>>,
    ) -> Option<WlSurface> {
        self.handle_close_destroy(surface.wl_surface(), close_pointer);
        let index = self
            .views
            .iter()
            .position(|view| view.root_surface() == surface.wl_surface())?;
        self.remember_closing_geometry(self.views[index].id());
        let view = self.views.remove(index);
        let mapped = self.desktop.is_mapped(view.id());
        self.cancel_floating_resize(view.id());
        self.close_minimize_presentation(view.id());
        self.desktop.remove_view(view.id());
        self.forget_resize_view(view.id());
        self.sync_toplevel_configures();
        self.reconfigure_popups_if_transaction_idle();

        let wl_surface = view.root_surface().clone();
        info!(
            view = ?view.id(),
            kind = view.kind().label(),
            surface = ?wl_surface.id(),
            state = view.state_label(mapped),
            "destroyed XDG toplevel"
        );
        Some(wl_surface)
    }

    pub(crate) fn remove_popup(&mut self, surface: &PopupSurface) -> Option<WlSurface> {
        let index = self
            .popups
            .iter()
            .position(|popup| popup.surface.wl_surface() == surface.wl_surface())?;
        let popup = self.popups.remove(index);
        let wl_surface = popup.surface.wl_surface().clone();
        info!(
            surface = ?wl_surface.id(),
            mapped = popup.mapped,
            "destroyed XDG popup"
        );
        Some(wl_surface)
    }

    pub(crate) fn remove_surface(
        &mut self,
        surface: &WlSurface,
        close_pointer: Option<Point<f64, Logical>>,
    ) -> bool {
        let mut removed = self.remove_pending_x11_surface(surface);
        if let Some(index) = self
            .views
            .iter()
            .position(|view| view.root_surface() == surface)
        {
            self.handle_close_destroy(surface, close_pointer);
            let id = self.views[index].id();
            self.remember_closing_geometry(id);
            let view = self.views.remove(index);
            let mapped = self.desktop.is_mapped(view.id());
            self.cancel_floating_resize(view.id());
            self.close_minimize_presentation(view.id());
            self.desktop.remove_view(view.id());
            self.forget_resize_view(id);
            removed = true;
            debug!(
                view = ?view.id(),
                kind = view.kind().label(),
                surface = ?surface.id(),
                state = view.state_label(mapped),
                "removed managed toplevel after wl_surface destruction"
            );
        }

        if let Some(index) = self
            .popups
            .iter()
            .position(|popup| popup.surface.wl_surface() == surface)
        {
            let popup = self.popups.remove(index);
            removed = true;
            debug!(
                surface = ?surface.id(),
                mapped = popup.mapped,
                "removed XDG popup after wl_surface destruction"
            );
        }
        if removed {
            self.sync_toplevel_configures();
            self.reconfigure_popups_if_transaction_idle();
        }
        removed
    }

    pub(crate) fn prune_dead(
        &mut self,
        close_pointer: Option<(&WlSurface, Point<f64, Logical>)>,
    ) -> bool {
        let mut removed_view = false;
        let mut index = 0;
        while index < self.views.len() {
            if self.views[index].root_surface().is_alive() {
                index += 1;
                continue;
            }

            let surface = self.views[index].root_surface().clone();
            let pointer = close_pointer
                .filter(|(closing, _)| *closing == &surface)
                .map(|(_, point)| point);
            self.handle_close_destroy(&surface, pointer);
            let id = self.views[index].id();
            self.remember_closing_geometry(id);
            let view = self.views.remove(index);
            self.cancel_floating_resize(view.id());
            self.close_minimize_presentation(view.id());
            self.desktop.remove_view(view.id());
            self.forget_resize_view(id);
            removed_view = true;
            debug!(
                view = ?view.id(),
                kind = view.kind().label(),
                surface = ?view.root_surface().id(),
                "pruned disconnected managed toplevel"
            );
        }

        let popup_count = self.popups.len();
        self.popups.retain(|popup| {
            let retain = popup.surface.alive();
            if !retain {
                debug!(
                    surface = ?popup.surface.wl_surface().id(),
                    "pruned disconnected XDG popup"
                );
            }
            retain
        });
        if removed_view {
            self.sync_toplevel_configures();
            self.reconfigure_popups_if_transaction_idle();
        }
        removed_view || popup_count != self.popups.len()
    }
}
