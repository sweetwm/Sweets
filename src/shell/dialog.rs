use smithay::reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface};
use smithay::wayland::{
    compositor::with_states,
    shell::xdg::{XdgToplevelSurfaceData, dialog::ToplevelDialogHint},
};

use crate::desktop::ViewId;

const MAX_MODAL_DEPTH: usize = 16;

use super::{ShellState, View};

#[derive(Debug, Eq, PartialEq)]
enum ModalFocusResolution {
    Unchanged,
    Redirect(ViewId),
    Cycle,
    TooDeep,
}

fn resolve_modal_focus(
    parent: ViewId,
    mut child_of: impl FnMut(ViewId) -> Option<ViewId>,
) -> ModalFocusResolution {
    let mut current = parent;
    let mut visited = [None; MAX_MODAL_DEPTH];
    for depth in 0..MAX_MODAL_DEPTH {
        visited[depth] = Some(current);
        let Some(child) = child_of(current) else {
            return if current == parent {
                ModalFocusResolution::Unchanged
            } else {
                ModalFocusResolution::Redirect(current)
            };
        };
        if visited[..=depth].contains(&Some(child)) {
            return ModalFocusResolution::Cycle;
        }
        current = child;
    }
    if child_of(current).is_none() {
        ModalFocusResolution::Redirect(current)
    } else {
        ModalFocusResolution::TooDeep
    }
}

impl ShellState {
    fn is_modal_child_of(child: &View, parent: &View) -> bool {
        if child.id() == parent.id() {
            return false;
        }
        if let Some(surface) = child.xdg_toplevel() {
            let modal = with_states(surface.wl_surface(), |states| {
                states
                    .data_map
                    .get::<XdgToplevelSurfaceData>()
                    .and_then(|attributes| attributes.lock().ok())
                    .is_some_and(|attributes| attributes.dialog_hint == ToplevelDialogHint::Modal)
            });
            return modal && child.parent_surface().as_ref() == Some(parent.root_surface());
        }
        child.x11_surface().is_some_and(|surface| {
            surface.is_modal()
                && surface
                    .is_transient_for()
                    .zip(parent.x11_window_id())
                    .is_some_and(|(child_parent, parent_window)| child_parent == parent_window)
        })
    }

    fn modal_child(&self, parent: ViewId, focusable_only: bool) -> Option<ViewId> {
        let parent = self.views.iter().find(|view| view.id() == parent)?;
        if focusable_only {
            let topmost = self.desktop.stacking_top_to_bottom().find(|id| {
                self.views
                    .iter()
                    .find(|view| view.id() == *id)
                    .is_some_and(|child| {
                        self.desktop.is_mapped(child.id())
                            && !self.desktop.is_closing(child.id())
                            && !self.desktop.is_minimized(child.id())
                            && !self.desktop.is_occluded_by_layout(child.id())
                            && Self::is_modal_child_of(child, parent)
                    })
            });
            if topmost.is_some() {
                return topmost;
            }
        }
        self.views
            .iter()
            .rev()
            .find(|child| {
                self.desktop.is_mapped(child.id())
                    && !self.desktop.is_closing(child.id())
                    && (!focusable_only
                        || (!self.desktop.is_minimized(child.id())
                            && !self.desktop.is_occluded_by_layout(child.id())))
                    && Self::is_modal_child_of(child, parent)
            })
            .map(View::id)
    }

    pub(super) fn has_mapped_modal_child(&self, parent: ViewId) -> bool {
        self.modal_child(parent, false).is_some()
    }

    pub(super) fn redirects_modal_focus(&self, parent: ViewId) -> bool {
        self.window.modal_parent().focus() == sweets_config::ModalParentFocus::Dialog
            && matches!(
                resolve_modal_focus(parent, |id| self.modal_child(id, true)),
                ModalFocusResolution::Redirect(_)
            )
    }

    pub(super) fn modal_focus_exclusions(&self) -> Vec<ViewId> {
        if self.window.modal_parent().focus() != sweets_config::ModalParentFocus::Dialog {
            return Vec::new();
        }
        self.views
            .iter()
            .map(View::id)
            .filter(|id| self.redirects_modal_focus(*id))
            .collect()
    }

    /// returns the deepest eligible modal child, or the original view when the
    /// client supplied a cycle or a chain longer than the accepted bound
    pub(crate) fn explicit_modal_focus_target(&self, parent: ViewId) -> ViewId {
        if self.window.modal_parent().focus() != sweets_config::ModalParentFocus::Dialog {
            return parent;
        }
        match resolve_modal_focus(parent, |id| self.modal_child(id, true)) {
            ModalFocusResolution::Unchanged => parent,
            ModalFocusResolution::Redirect(target) => {
                tracing::debug!(
                    ?parent,
                    ?target,
                    "redirected explicit focus to modal dialog"
                );
                target
            }
            ModalFocusResolution::Cycle => {
                tracing::debug!(
                    ?parent,
                    "refused modal focus redirect with cyclic parent links"
                );
                parent
            }
            ModalFocusResolution::TooDeep => {
                tracing::debug!(?parent, "refused modal focus redirect beyond depth bound");
                parent
            }
        }
    }

    pub(super) fn deliver_explicit_modal_focus(&mut self) -> Option<super::KeyboardFocusChange> {
        if let Some(current) = self.desktop.focused() {
            let target = self.explicit_modal_focus_target(current);
            if target != current {
                return self
                    .activate_toplevel_by_id(target, super::CoverPolicy::Keep)
                    .1;
            }
        }
        self.deliver_keyboard_focus()
    }

    pub(crate) fn retain_dialog_focus_on_pointer_entry(&self, surface: &WlSurface) -> bool {
        let Some(candidate) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
        else {
            return false;
        };
        let Some(focused) = self.desktop.focused().and_then(|focused| {
            self.views
                .iter()
                .find(|view| view.id() == focused && self.desktop.is_floating(focused))
        }) else {
            return false;
        };
        // some synchronous toolkit dialogs omit both an XDG parent and the
        // dialog hint. Their immutable app ID plus constraint-driven floating
        // is the only stable relationship available to hover-focus policy.
        let same_client = focused
            .root_surface()
            .id()
            .same_client_as(&candidate.root_surface().id());
        let same_app_id = focused
            .opening_app_id()
            .zip(candidate.opening_app_id())
            .is_some_and(|(focused, candidate)| !focused.is_empty() && focused == candidate);
        focused.id() != candidate.id()
            && focused.is_dialog_like_for_pointer_focus()
            && (same_client || same_app_id)
    }

    pub(crate) fn sync_toplevel_parent(&mut self, surface: &WlSurface) -> bool {
        let Some(parent) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .and_then(View::parent_surface)
        else {
            let Some(id) = self.view_id(surface) else {
                return false;
            };
            let mapped = self.desktop.is_mapped(id);
            if mapped {
                self.capture_resize_presentation();
            }
            let changed = self.desktop.set_view_parent(id, None);
            if mapped {
                if changed {
                    self.stage_resize_transaction();
                } else {
                    self.finish_resize_transactions();
                }
            }
            self.finish_dialog_update();
            return changed;
        };
        self.set_dialog_parent(surface, &parent)
    }

    pub(crate) fn toplevel_has_parent(&self, surface: &WlSurface) -> bool {
        self.views
            .iter()
            .find(|view| view.root_surface() == surface)
            .and_then(View::parent_surface)
            .is_some()
    }

    pub(crate) fn set_dialog_floating(&mut self, surface: &WlSurface) -> bool {
        let Some(id) = self.view_id(surface) else {
            return false;
        };
        if !self.desktop.set_dialog_floating(id) {
            return false;
        }
        self.finish_dialog_update();
        true
    }

    pub(crate) fn set_dialog_parent(&mut self, surface: &WlSurface, parent: &WlSurface) -> bool {
        let Some(id) = self.view_id(surface) else {
            return false;
        };
        let Some(parent) = self.view_id(parent) else {
            return self.set_dialog_floating(surface);
        };
        let mapped = self.desktop.is_mapped(id);
        if mapped {
            self.capture_resize_presentation();
        }
        let changed = self.desktop.set_view_parent(id, Some(parent));
        if !self.desktop.set_dialog_parent(id, parent) && !changed {
            if mapped {
                self.finish_resize_transactions();
            }
            return false;
        }
        if mapped {
            self.stage_resize_transaction();
        }
        self.finish_dialog_update();
        true
    }

    pub(super) fn view_id(&self, surface: &WlSurface) -> Option<crate::desktop::ViewId> {
        self.views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(View::id)
    }

    fn finish_dialog_update(&mut self) {
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
    }
}

#[cfg(test)]
mod tests {
    use super::{ModalFocusResolution, resolve_modal_focus};
    use crate::desktop::ViewId;

    #[test]
    fn modal_focus_follows_chains_and_refuses_cycles_or_unbounded_depth() {
        let id = ViewId::for_test;
        assert_eq!(
            resolve_modal_focus(id(1), |view| match view.number() {
                1 => Some(id(2)),
                2 => Some(id(3)),
                _ => None,
            }),
            ModalFocusResolution::Redirect(id(3))
        );
        assert_eq!(
            resolve_modal_focus(id(1), |view| match view.number() {
                1 => Some(id(2)),
                2 => Some(id(1)),
                _ => None,
            }),
            ModalFocusResolution::Cycle
        );
        assert_eq!(
            resolve_modal_focus(id(1), |view| Some(id(view.number() + 1))),
            ModalFocusResolution::TooDeep
        );
        assert_eq!(
            resolve_modal_focus(id(1), |view| (view.number() <= 16)
                .then(|| id(view.number() + 1))),
            ModalFocusResolution::Redirect(id(17))
        );
    }
}
