use smithay::{
    desktop::utils::{surface_primary_scanout_output, with_surfaces_surface_tree},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle},
};

use tracing::debug;

use super::{KeyboardFocusChange, ShellState, View};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WindowedFullscreen {
    Unchanged,
    Sent,
    LeftFullscreen,
}

impl ShellState {
    /// acknowledges a refused XDG maximize or fullscreen request with a
    /// configure carrying the compositor's retained state
    pub(crate) fn acknowledge_toplevel_state_request(&mut self, surface: &WlSurface) {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(View::id)
        else {
            return;
        };
        let configured = self.sync_toplevel_configure(id);
        if !configured {
            self.views
                .iter()
                .find(|view| view.id() == id)
                .map(View::send_configure);
        }
    }

    pub(crate) fn toggle_focused_fullscreen(&mut self) -> (bool, Option<KeyboardFocusChange>) {
        let Some(focused) = self.desktop.focused() else {
            return (false, self.deliver_keyboard_focus());
        };
        let resolved = self.resolve_windowed_fullscreen_request(focused);
        let fullscreen = !self.desktop.is_fullscreen(focused);
        let changed = self.set_fullscreen_transactional(focused, None, fullscreen);
        let changed = self.settle_resolved_windowed_fullscreen(focused, resolved, changed);
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn toggle_focused_windowed_fullscreen(
        &mut self,
    ) -> (WindowedFullscreen, Option<KeyboardFocusChange>) {
        let Some(focused) = self.desktop.focused() else {
            return (WindowedFullscreen::Unchanged, self.deliver_keyboard_focus());
        };
        let windowed = !self
            .views
            .iter()
            .find(|view| view.id() == focused)
            .is_some_and(View::windowed_fullscreen);
        let outcome = self.set_windowed_fullscreen(focused, windowed);
        (outcome, self.deliver_keyboard_focus())
    }

    fn set_windowed_fullscreen(
        &mut self,
        id: crate::desktop::ViewId,
        windowed: bool,
    ) -> WindowedFullscreen {
        if !self.desktop.is_mapped(id) {
            debug!(view = ?id, "refused windowed fullscreen for an unmapped view");
            return WindowedFullscreen::Unchanged;
        }
        let Some(view) = self.views.iter_mut().find(|view| view.id() == id) else {
            return WindowedFullscreen::Unchanged;
        };
        if view.is_x11() {
            debug!(view = ?id, "refused windowed fullscreen for an X11 view");
            return WindowedFullscreen::Unchanged;
        }
        if !view.set_windowed_fullscreen(windowed) {
            return WindowedFullscreen::Unchanged;
        }
        // the view keeps its geometry, so the only thing that has to reach the
        // client is the state itself. Leaving real fullscreen does move it
        if windowed && self.desktop.is_fullscreen(id) {
            let left = self.set_fullscreen_transactional(id, None, false);
            debug!(view = ?id, left, "converted real fullscreen to windowed fullscreen");
            // a refused desktop change sends no configure of its own, so the
            // state still has to be pushed and the outcome is only Sent
            if !left {
                self.sync_toplevel_configure(id);
                return WindowedFullscreen::Sent;
            }
            return WindowedFullscreen::LeftFullscreen;
        }
        self.sync_toplevel_configure(id);
        debug!(view = ?id, windowed, "changed windowed fullscreen state");
        WindowedFullscreen::Sent
    }

    /// a cleared windowed state still has to reach the client when the desktop
    /// itself did not change, or the configure carrying it never goes out
    fn settle_resolved_windowed_fullscreen(
        &mut self,
        id: crate::desktop::ViewId,
        resolved: bool,
        changed: bool,
    ) -> bool {
        if resolved && !changed {
            self.sync_toplevel_configure(id);
        }
        changed || resolved
    }

    fn resolve_windowed_fullscreen_request(&mut self, id: crate::desktop::ViewId) -> bool {
        self.views
            .iter_mut()
            .find(|view| view.id() == id)
            .is_some_and(|view| view.set_windowed_fullscreen(false))
    }

    pub(crate) fn set_toplevel_fullscreen(
        &mut self,
        surface: &WlSurface,
        requested_output: Option<&str>,
        fullscreen: bool,
        force_configure: bool,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(View::id)
        else {
            return (false, self.deliver_keyboard_focus());
        };
        let resolved = self.resolve_windowed_fullscreen_request(id);
        let presentation_changes = self.desktop.is_fullscreen(id) != fullscreen
            || requested_output
                .is_some_and(|requested| self.desktop.output_name_for_view(id) != Some(requested));
        if presentation_changes {
            let changed = self.set_fullscreen_transactional(id, requested_output, fullscreen);
            if force_configure && !changed {
                self.views
                    .iter()
                    .find(|view| view.id() == id)
                    .filter(|_| self.desktop.is_mapped(id))
                    .map(View::send_configure);
            }
            let changed = self.settle_resolved_windowed_fullscreen(id, resolved, changed);
            return (changed, self.deliver_keyboard_focus());
        }
        let configured = self.sync_toplevel_configure(id);
        if force_configure && !configured {
            self.views
                .iter()
                .find(|view| view.id() == id)
                .filter(|_| self.desktop.is_mapped(id))
                .map(View::send_configure);
        }
        let changed = self.settle_resolved_windowed_fullscreen(id, resolved, false);
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn set_toplevel_fullscreen_by_id(
        &mut self,
        id: crate::desktop::ViewId,
        fullscreen: bool,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(surface) = self
            .views
            .iter()
            .find(|view| view.id() == id && self.desktop.is_mapped(id))
            .map(|view| view.root_surface().clone())
        else {
            return (false, self.deliver_keyboard_focus());
        };
        self.set_toplevel_fullscreen(&surface, None, fullscreen, false)
    }

    pub(crate) fn toggle_focused_maximized(&mut self) -> (bool, Option<KeyboardFocusChange>) {
        let Some(focused) = self.desktop.focused() else {
            return (false, self.deliver_keyboard_focus());
        };
        let maximized = !self.desktop.is_maximized(focused);
        let changed = self.set_maximized_transactional(focused, maximized);
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn set_toplevel_maximized(
        &mut self,
        surface: &WlSurface,
        maximized: bool,
        force_configure: bool,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(view) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
        else {
            return (false, self.deliver_keyboard_focus());
        };
        let id = view.id();
        if maximized != self.desktop.is_maximized(id) {
            let reply_to_xdg = force_configure && !view.is_x11() && self.desktop.is_mapped(id);
            let changed = self.set_maximized_transactional(id, maximized);
            if !changed && reply_to_xdg {
                self.acknowledge_toplevel_state_request(surface);
            }
            return (changed, self.deliver_keyboard_focus());
        }
        let configured = self.sync_toplevel_configure(id);
        if force_configure && !configured {
            self.views
                .iter()
                .find(|view| view.id() == id)
                .filter(|_| self.desktop.is_mapped(id))
                .map(View::send_configure);
        }
        (false, self.deliver_keyboard_focus())
    }

    pub(crate) fn set_toplevel_maximized_by_id(
        &mut self,
        id: crate::desktop::ViewId,
        maximized: bool,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(surface) = self
            .views
            .iter()
            .find(|view| view.id() == id && self.desktop.is_mapped(id))
            .map(|view| view.root_surface().clone())
        else {
            return (false, self.deliver_keyboard_focus());
        };
        self.set_toplevel_maximized(&surface, maximized, false)
    }

    fn set_maximized_transactional(&mut self, id: crate::desktop::ViewId, maximized: bool) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.set_maximized(id, maximized) {
            debug!(?id, maximized, "declined maximize state change");
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        if !self.presentation.is_active() {
            self.reconfigure_popups_for_output();
        }
        true
    }

    /// applies a fullscreen state change through the held presentation
    fn set_fullscreen_transactional(
        &mut self,
        id: crate::desktop::ViewId,
        requested_output: Option<&str>,
        fullscreen: bool,
    ) -> bool {
        let special_visible = self.desktop.special_workspace_visible();
        self.capture_resize_presentation();
        if !self
            .desktop
            .set_fullscreen(id, requested_output, fullscreen)
        {
            self.finish_resize_transactions();
            self.settle_window_resizes();
            return false;
        }
        self.finish_special_workspace_change(special_visible);
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        if !self.presentation.is_active() {
            self.reconfigure_popups_for_output();
        }
        true
    }

    pub(crate) fn minimize_focused(&mut self) -> (bool, Option<KeyboardFocusChange>) {
        let Some(focused) = self.desktop.focused() else {
            return (false, self.deliver_keyboard_focus());
        };
        let changed = self.set_minimized_transactional(focused, true);
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn restore_last_minimized(&mut self) -> (bool, Option<KeyboardFocusChange>) {
        let Some(id) = self.desktop.last_minimized() else {
            return (false, self.deliver_keyboard_focus());
        };
        self.capture_resize_presentation();
        let animate_restore = if self.minimize_animation_is_admitted(id) {
            self.mark_restore_fade(id)
        } else {
            self.settle_minimize_transition(id);
            false
        };
        if !self.desktop.set_minimized(id, false) {
            self.finish_resize_transactions();
            return (false, self.deliver_keyboard_focus());
        }
        if let Some(workspace) = self.desktop.workspace_for_view(id) {
            if let Some(workspace) = workspace.numbered() {
                if self.desktop.switch_workspace(workspace) {
                    self.settle_window_close_fades();
                }
            } else {
                if self.desktop.reveal_special_workspace(workspace) {
                    self.settle_window_close_fades();
                }
            }
        }
        self.desktop.focus(id);
        if self.desktop.focused() == Some(id) {
            self.desktop.reveal_view(id);
        }
        if animate_restore {
            self.stage_minimize_transaction(id, true);
        } else {
            self.stage_resize_transaction();
        }
        self.sync_toplevel_configures();
        (true, self.deliver_keyboard_focus())
    }

    pub(crate) fn set_toplevel_minimized(
        &mut self,
        surface: &WlSurface,
        minimized: bool,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(View::id)
        else {
            return (false, self.deliver_keyboard_focus());
        };
        let changed = self.set_minimized_transactional(id, minimized);
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn set_toplevel_minimized_by_id(
        &mut self,
        id: crate::desktop::ViewId,
        minimized: bool,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(surface) = self
            .views
            .iter()
            .find(|view| view.id() == id && self.desktop.is_mapped(id))
            .map(|view| view.root_surface().clone())
        else {
            return (false, self.deliver_keyboard_focus());
        };
        self.set_toplevel_minimized(&surface, minimized)
    }

    pub(super) fn set_minimized_transactional(
        &mut self,
        id: crate::desktop::ViewId,
        minimized: bool,
    ) -> bool {
        if minimized && let Some(name) = self.desktop.scratchpad_name_for_view(id) {
            return self
                .request_scratchpad(
                    &name,
                    sweets_config::ScratchpadAction::Hide,
                    std::time::Instant::now(),
                    std::time::Duration::ZERO,
                )
                .0
                .switched;
        }
        if self.desktop.is_minimized(id) == minimized {
            return false;
        }
        let admitted = self.minimize_animation_is_admitted(id);
        if !admitted {
            self.settle_minimize_transition(id);
        }
        let animate_minimize = if !admitted {
            self.capture_resize_presentation();
            false
        } else if minimized {
            let animated = self.begin_minimize_presentation(id);
            if !animated {
                self.capture_resize_presentation();
            }
            animated
        } else {
            self.capture_resize_presentation();
            self.mark_restore_fade(id)
        };
        if !self.desktop.set_minimized(id, minimized) {
            self.finish_resize_transactions();
            return false;
        }
        if animate_minimize {
            self.stage_minimize_transaction(id, !minimized);
        } else {
            self.stage_resize_transaction();
        }
        self.sync_toplevel_configures();
        true
    }

    pub(crate) fn focused_is_fullscreen(&self) -> bool {
        self.desktop
            .focused()
            .is_some_and(|id| self.desktop.is_fullscreen(id))
    }

    pub(crate) fn fullscreen_output_names(&self) -> Vec<&str> {
        self.desktop.fullscreen_output_names()
    }

    fn held_fullscreen_outputs<'a>(
        &'a self,
        covers: &'a [super::transaction::PresentedCover],
    ) -> impl Iterator<Item = &'a str> {
        covers
            .iter()
            .filter(|cover| cover.kind == super::transaction::CoverKind::Fullscreen)
            .filter_map(|cover| self.presented_output_name(cover.view))
    }

    pub(crate) fn presented_fullscreen_output_names(&self) -> Vec<&str> {
        self.presented_cover_state().map_or_else(
            || self.fullscreen_output_names(),
            |covers| self.held_fullscreen_outputs(covers).collect(),
        )
    }

    pub(crate) fn presented_fullscreen_at(&self, point: Point<f64, Logical>) -> bool {
        self.presented_cover_state().map_or_else(
            || self.fullscreen_at(point),
            |covers| {
                self.held_fullscreen_outputs(covers).any(|output| {
                    self.desktop.output_bounds(output).is_some_and(|bounds| {
                        Rectangle::<i32, Logical>::new(bounds.location.into(), bounds.size.into())
                            .to_f64()
                            .contains(point)
                    })
                })
            },
        )
    }

    pub(crate) fn fullscreen_tearing_candidate(
        &self,
        output: &str,
        rules: &[sweets_config::WindowRule],
    ) -> Option<crate::rendering::TearingCandidate> {
        let mut views = self.views.iter().filter(|view| {
            let id = view.id();
            self.desktop.is_mapped(id)
                && self.desktop.is_visible(id)
                && self.desktop.is_fullscreen(id)
                && self.desktop.output_name_for_view(id) == Some(output)
                && self.window_visual_frame(id).is_some_and(|frame| {
                    !frame.special()
                        && frame.output_name() == output
                        && self.desktop.output_bounds(output) == Some(frame.geometry().content())
                })
        });
        let view = views.next()?;
        if views.next().is_some() {
            return None;
        }
        Some(crate::rendering::TearingCandidate {
            window: sweets_ipc::WindowId(view.id().number()),
            root: view.root_surface().clone(),
            rule: view.tearing_rule(rules),
        })
    }

    pub(crate) fn fullscreen_appearance_animating(&self, output: &str) -> bool {
        self.views.iter().any(|view| {
            let id = view.id();
            self.desktop.is_fullscreen(id)
                && self.desktop.output_name_for_view(id) == Some(output)
                && (view.opacity_fade.is_live()
                    || view.border_fade.is_live()
                    || view.shadow_fade.is_live())
        })
    }

    pub(crate) fn owns_fullscreen_window(
        &self,
        output: &str,
        window: sweets_ipc::WindowId,
    ) -> bool {
        self.mapped_view_id(window.0).is_some_and(|id| {
            self.desktop.is_fullscreen(id)
                && self.desktop.is_visible(id)
                && self.desktop.output_name_for_view(id) == Some(output)
        })
    }

    pub(crate) fn capture_view_on_output(&self, id: u64, output: &str) -> bool {
        self.views.iter().any(|view| {
            view.id().number() == id
                && self.desktop.is_mapped(view.id())
                && (self
                    .window_visual_frame(view.id())
                    .is_some_and(|frame| frame.output_name() == output)
                    || self.desktop.output_name_for_view(view.id()) == Some(output))
        })
    }

    pub(crate) fn on_demand_adaptive_sync_outputs(&self) -> Vec<String> {
        let mut outputs = Vec::new();
        for view in &self.views {
            let id = view.id();
            if !on_demand_adaptive_sync_eligible(
                self.desktop.is_mapped(id),
                self.desktop.is_visible(id),
                self.desktop.is_fullscreen(id),
                view.opening_decision()
                    .and_then(|decision| decision.policy().adaptive_sync()),
            ) {
                continue;
            }
            let Some(output_name) = self.desktop.output_name_for_view(id).map(str::to_owned) else {
                continue;
            };
            let mut assigned = false;
            with_surfaces_surface_tree(view.root_surface(), |surface, states| {
                assigned |= surface_primary_scanout_output(surface, states)
                    .is_some_and(|output| output.name() == output_name);
            });
            if assigned && !outputs.contains(&output_name) {
                outputs.push(output_name);
            }
        }
        outputs
    }

    pub(crate) fn fullscreen_at(&self, point: Point<f64, Logical>) -> bool {
        self.desktop.fullscreen_at((point.x, point.y))
    }
}

fn on_demand_adaptive_sync_eligible(
    mapped: bool,
    visible: bool,
    fullscreen: bool,
    opted_in: Option<bool>,
) -> bool {
    mapped && visible && fullscreen && opted_in == Some(true)
}

#[cfg(test)]
mod tests {
    use super::{ShellState, on_demand_adaptive_sync_eligible};

    #[test]
    fn empty_restore_does_not_freeze_an_in_progress_presentation() {
        let mut shell = ShellState::default();
        shell.install_empty_held_presentation_for_test();

        let (changed, _focus) = shell.restore_last_minimized();

        assert!(!changed);
        assert!(shell.has_held_presentation_for_test());
    }

    #[test]
    fn on_demand_adaptive_sync_requires_every_fullscreen_visibility_gate() {
        assert!(on_demand_adaptive_sync_eligible(
            true,
            true,
            true,
            Some(true)
        ));
        assert!(!on_demand_adaptive_sync_eligible(
            false,
            true,
            true,
            Some(true)
        ));
        assert!(!on_demand_adaptive_sync_eligible(
            true,
            false,
            true,
            Some(true)
        ));
        assert!(!on_demand_adaptive_sync_eligible(
            true,
            true,
            false,
            Some(true)
        ));
        assert!(!on_demand_adaptive_sync_eligible(true, true, true, None));
        assert!(!on_demand_adaptive_sync_eligible(
            true,
            true,
            true,
            Some(false)
        ));
    }
}
