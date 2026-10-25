//! a bar press reorders inside the bar and detaches after leaving it
use super::{ShellState, WindowGrabSource, WindowGrabStart};
use crate::desktop::{GrabKind, MovePoint};

impl ShellState {
    fn pending_tab_drop(
        &self,
        grab: &WindowGrabStart,
        point: MovePoint,
    ) -> Option<super::super::tabs::TabInsertion> {
        let WindowGrabStart::TabPending {
            view_id, pointer, ..
        } = grab
        else {
            return None;
        };
        if (point.location.0 - pointer.0).hypot(point.location.1 - pointer.1) < 8.0 {
            return None;
        }
        self.drop_tab_under(point, None)
            .filter(|hit| self.desktop.can_reorder_tab(*view_id, hit.target))
    }

    pub(super) fn update_pending_tab_drop(
        &mut self,
        grab: &WindowGrabStart,
        point: MovePoint,
    ) -> bool {
        let target = self.pending_tab_drop(grab, point);
        self.refresh_tab_insert_hint(grab.view_id(), target)
    }

    pub(super) fn finish_pending_tab_drop(
        &mut self,
        grab: &WindowGrabStart,
        point: MovePoint,
    ) -> super::super::WindowGrabFinish {
        let target = self.pending_tab_drop(grab, point);
        self.clear_insert_hint();
        if let Some(target) = target {
            self.capture_resize_presentation();
            if self.desktop.reorder_tab(grab.view_id(), target.target) {
                self.stage_resize_transaction();
            } else {
                self.finish_resize_transactions();
            }
        }
        super::super::WindowGrabFinish {
            focus: self.deliver_keyboard_focus(),
            topology_changed: false,
        }
    }

    pub(super) fn start_detached_tab_move(
        &mut self,
        grab: &mut WindowGrabStart,
        point: (f64, f64),
    ) -> bool {
        let WindowGrabStart::TabPending {
            view_id,
            pointer,
            bar,
        } = grab
        else {
            return true;
        };
        let id = *view_id;
        let distance = (point.0 - pointer.0).hypot(point.1 - pointer.1);
        let over_bar = smithay::utils::Rectangle::<i32, smithay::utils::Logical>::new(
            bar.location.into(),
            bar.size.into(),
        )
        .to_f64()
        .contains(point);
        if distance < 8.0 || over_bar {
            return false;
        }
        let Some(root) = self
            .views
            .iter()
            .find(|view| view.id() == id)
            .map(|view| view.root_surface().clone())
        else {
            return false;
        };
        let Some(start) =
            self.begin_window_grab(&root, GrabKind::Move, WindowGrabSource::TabDetach)
        else {
            return false;
        };
        *grab = start;
        true
    }
}
