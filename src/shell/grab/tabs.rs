//! tab press stays a click until the pointer leaves the bar
use super::{ShellState, WindowGrabSource, WindowGrabStart};
use crate::desktop::GrabKind;

impl ShellState {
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
