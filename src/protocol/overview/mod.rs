mod hints;

use smithay::{
    backend::input::InputTime,
    utils::{Logical, Point},
};
use sweets_config::OverviewStyle;

use super::State;

pub(super) struct OverviewPress {
    pub(super) origin: Point<f64, Logical>,
    pub(super) hit: Option<crate::shell::overview::OverviewHit>,
    travelled: bool,
    anchor: Option<Point<f64, Logical>>,
}

impl State {
    pub(crate) fn overview_open(&self) -> bool {
        self.shell.overview_open()
    }
    pub(crate) fn overview_presented(&self) -> bool {
        self.shell.overview_presented()
    }

    pub(crate) fn overview_owns_input(&self) -> bool {
        self.overview_open() || self.overview_presented()
    }

    pub(crate) fn toggle_overview(&mut self, style: Option<OverviewStyle>) {
        if self.overview_request_available().is_err() {
            return;
        }
        if self.shell.overview_is_driven() {
            self.cancel_compositor_swipe();
            return;
        }
        let _ = self.set_overview_open(!self.overview_open(), style);
    }

    pub(crate) fn set_overview_open(
        &mut self,
        open: bool,
        style: Option<OverviewStyle>,
    ) -> Result<bool, &'static str> {
        self.overview_request_available()?;
        if self.shell.overview_is_driven() {
            tracing::debug!(open, "overview request refused during a driven swipe");
            return Err("Overview is controlled by an active swipe");
        }
        if open == self.overview_open() {
            return Ok(false);
        }
        if !self.shell.set_overview_open(open, style) {
            return Err("Overview is unavailable during direct manipulation");
        }
        self.finish_overview_change();
        Ok(true)
    }

    fn overview_request_available(&self) -> Result<(), &'static str> {
        if self.is_session_locked()
            || (self.pointer().is_grabbed() && !self.overview_dnd_allowed())
            || self.keyboard.is_grabbed()
        {
            tracing::debug!("overview request refused while locked or grabbed");
            return Err("Overview is unavailable while locked or grabbed");
        }
        Ok(())
    }

    pub(crate) fn settle_overview_for_reload(&mut self) {
        self.cancel_dnd_overview();
        self.shell.cancel_overview_hints();
        self.shell.forget_overview_scroll();
        if self.shell.overview_is_driven() {
            self.cancel_compositor_swipe();
        }
        let owned = self.overview_owns_input();
        if owned {
            self.cancel_window_grab();
            self.cancel_overview_click();
        }
        if self.shell.rebase_overview_for_reload() {
            if owned && !self.overview_owns_input() {
                self.finish_overview_change();
            }
            self.request_redraw();
        }
    }

    pub(crate) fn replace_overview_config(&mut self, config: sweets_config::OverviewConfig) {
        self.shell.replace_overview_config(config);
        self.request_redraw();
    }

    pub(in crate::protocol) fn finish_overview_change(&mut self) {
        self.cancel_recent_windows(crate::switcher::SwitcherCancel::Overview);
        self.cancel_overview_click();
        self.deactivate_pointer_constraint(InputTime::now(), false);
        self.clear_text_input_focus();
        self.update_keyboard_focus();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.request_redraw();
    }

    pub(in crate::protocol) fn begin_overview_click(&mut self) {
        self.redraw_requested |= self.shell.cancel_overview_hints();
        self.overview_press = Some(OverviewPress {
            origin: self.input.pointer_location,
            hit: self.shell.overview_hit(self.input.pointer_location),
            travelled: false,
            anchor: self
                .shell
                .overview_tile_at(self.input.pointer_location)
                .and_then(|tile| tile.projection.inverse_visible(self.input.pointer_location)),
        });
    }

    pub(in crate::protocol) fn advance_overview_press(&mut self) {
        let Some(mut press) = self.overview_press.take() else {
            return;
        };
        let delta = self.input.pointer_location - press.origin;
        press.travelled |= delta.x * delta.x + delta.y * delta.y > 64.0;
        if press.travelled
            && self.overview_open()
            && let Some(view) = press.hit.as_ref().and_then(|hit| hit.view)
            && let Some(anchor) = press.anchor
            && self.start_overview_grab(view, press.origin, anchor)
        {
            return;
        }
        self.overview_press = Some(press);
    }

    pub(in crate::protocol) fn close_overview_window_under_pointer(&mut self) {
        if self.overview_open()
            && let Some(view) = self
                .shell
                .overview_hit(self.input.pointer_location)
                .and_then(|hit| hit.view)
        {
            self.shell.close_toplevel_by_id(view);
            self.request_redraw();
        }
    }

    pub(in crate::protocol) fn cancel_overview_click(&mut self) {
        if self.overview_press.take().is_some() {
            self.input.suppress_button(super::input::grab::BTN_LEFT);
        }
    }

    pub(in crate::protocol) fn finish_overview_click(&mut self) {
        let Some(press) = self.overview_press.take() else {
            return;
        };
        let delta = self.input.pointer_location - press.origin;
        if press.travelled || delta.x * delta.x + delta.y * delta.y > 64.0 {
            return;
        }
        if let Some(hit) = press.hit {
            if self
                .shell
                .overview_hit(self.input.pointer_location)
                .as_ref()
                != Some(&hit)
            {
                return;
            }
            let change = self.shell.focus_output_named(&hit.output_name);
            self.apply_keyboard_focus(change);
            if let Some(view) = hit.view {
                self.focus_view(view, crate::shell::CoverPolicy::Exit);
            } else {
                self.switch_workspace(hit.workspace);
            }
        }
        if self.overview_open() {
            self.toggle_overview(None);
        }
    }

    pub(crate) fn overview_withholds_keyboard(&self) -> bool {
        self.overview_owns_input()
            && !self.is_session_locked()
            && self.keyboard.current_focus().is_none()
    }
}

impl State {
    pub(crate) fn take_overview_numbers_request(
        &mut self,
    ) -> Option<crate::notify::overview::NumbersRequest> {
        self.shell.take_overview_numbers_request()
    }
    pub(crate) fn retry_overview_numbers(&mut self) {
        self.shell.retry_overview_numbers();
    }
    pub(crate) fn apply_overview_numbers(
        &mut self,
        result: crate::notify::overview::NumbersResult,
    ) {
        self.redraw_requested |= self.shell.apply_overview_numbers(result);
    }
}
