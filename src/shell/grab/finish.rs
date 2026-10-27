//! pointer release hands the carried rectangle to the held presentation
use super::{ShellState, WindowGrabStart};
use crate::desktop::GrabKind;

impl ShellState {
    pub(crate) fn finish_window_grab(
        &mut self,
        grab: &WindowGrabStart,
        kind: GrabKind,
        point: impl Into<crate::desktop::MovePoint>,
    ) -> super::super::WindowGrabFinish {
        self.restore_presented_drag_strip();
        let point = point.into();
        let view_id = grab.view_id();
        if matches!(grab, WindowGrabStart::TabPending { .. }) {
            return self.finish_pending_tab_drop(grab, point);
        }
        let mut topology_changed = false;
        if let Some(grab) = grab.move_drop() {
            // resolve against the visible bar before capture can settle its presentation
            let tab = self.drop_tab_under(point, Some(view_id));
            tracing::debug!(view = ?view_id, point = ?point.location, tab = ?tab.map(|hit| hit.target), "resolved window drop");
            self.clear_insert_hint();
            self.capture_resize_presentation();
            // release from the drawn rectangle, including any centering residual
            let drawn = self.end_drag_centering(view_id);
            let finish = if grab.drop_intent() == Some(crate::desktop::MoveDropIntent::Floating) {
                self.desktop.finish_move_as_floating(grab, point, drawn)
            } else {
                self.desktop
                    .finish_tiled_move(grab, point, tab.map(|hit| hit.target))
            };
            let workspace_changed = finish.as_ref().map(|finish| finish.workspace_changed);
            topology_changed = workspace_changed.unwrap_or(false);
            let released_outer = finish
                .as_ref()
                .map(|finish| drawn.unwrap_or(finish.released_outer));
            if let Some(released_outer) = released_outer {
                self.retain_tiled_drop_release_presentation(view_id, released_outer);
            }
            // landing starts at the carried rectangle
            self.pending_layout_reposition =
                tiled_drop_reposition(view_id, workspace_changed, released_outer);
            self.stage_resize_transaction();
        } else if matches!(grab, WindowGrabStart::TiledResize(_)) {
            self.tiled_resize = None;
            self.finish_resize_transactions();
            self.reconfigure_popups_for_output();
        } else if kind == GrabKind::Move {
            let tab = if matches!(grab, WindowGrabStart::Floating { drop: Some(_), .. }) {
                None
            } else {
                self.drop_tab_under(point, Some(view_id))
            };
            self.capture_resize_presentation();
            let joined = tab.and_then(|hit| self.desktop.join_floating_on_tab(view_id, hit.target));
            topology_changed =
                joined.unwrap_or_else(|| self.desktop.finish_floating_move(view_id, point));
            if joined.is_some() {
                self.pending_layout_reposition =
                    super::super::relayout::LayoutRepositionPolicy::Fallback;
            }
            let committed_size = self
                .views
                .iter()
                .find(|view| view.id() == view_id)
                .and_then(|view| view.committed_size());
            let committed_size_changed = committed_size
                .is_some_and(|size| self.accept_floating_committed_size(view_id, size));
            if topology_changed || joined.is_some() {
                self.stage_resize_transaction();
            } else {
                self.finish_resize_transactions();
                if committed_size_changed {
                    self.reconfigure_popups_for_output();
                }
            }
        }
        let resizing = self
            .floating_resize
            .as_ref()
            .is_some_and(|resize| resize.view_id == view_id);
        if resizing {
            self.floating_resize = None;
            self.finish_resize_transactions();
            self.sync_toplevel_configure(view_id);
            self.reconfigure_popups_for_output();
        }
        self.desktop.clear_floating_snap();
        super::super::WindowGrabFinish {
            focus: self.deliver_keyboard_focus(),
            topology_changed,
        }
    }
}

fn tiled_drop_reposition(
    view_id: crate::desktop::ViewId,
    workspace_changed: Option<bool>,
    released_outer: Option<crate::layout::LayoutRect>,
) -> super::super::relayout::LayoutRepositionPolicy {
    match (workspace_changed, released_outer) {
        (Some(_), Some(released_outer)) => {
            super::super::relayout::LayoutRepositionPolicy::ForceMouseDrop {
                view_id,
                source_location: released_outer.location,
                cross_output: workspace_changed == Some(true),
            }
        }
        (Some(_), None) | (None, _) => super::super::relayout::LayoutRepositionPolicy::Disabled,
    }
}

#[cfg(test)]
mod tests {
    use super::tiled_drop_reposition;
    use crate::layout::LayoutRect;
    use crate::shell::relayout::LayoutRepositionPolicy;

    #[test]
    fn every_successful_tiled_drop_forces_position_handoff() {
        let view_id = crate::desktop::ViewId::for_test(1);
        let released_outer = LayoutRect::new((640, 180), (480, 720));
        assert_eq!(
            tiled_drop_reposition(view_id, Some(false), Some(released_outer)),
            LayoutRepositionPolicy::ForceMouseDrop {
                view_id,
                source_location: released_outer.location,
                cross_output: false,
            }
        );
        assert_eq!(
            tiled_drop_reposition(view_id, Some(true), Some(released_outer)),
            LayoutRepositionPolicy::ForceMouseDrop {
                view_id,
                source_location: released_outer.location,
                cross_output: true,
            }
        );
        assert_eq!(
            tiled_drop_reposition(view_id, None, None),
            LayoutRepositionPolicy::Disabled
        );
    }
}
