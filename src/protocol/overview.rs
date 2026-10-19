use smithay::{
    backend::input::InputTime,
    utils::{Logical, Point},
};

use super::State;

pub(super) struct OverviewPress {
    pub(super) origin: Point<f64, Logical>,
    pub(super) hit: Option<crate::shell::overview::OverviewHit>,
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

    pub(crate) fn toggle_overview(&mut self) {
        if self.is_session_locked() || self.pointer().is_grabbed() || self.keyboard.is_grabbed() {
            tracing::debug!("overview toggle refused while locked or grabbed");
            return;
        }
        if self.shell.toggle_overview() {
            self.finish_overview_change();
        }
    }

    pub(crate) fn settle_overview_for_reload(&mut self) {
        let owned = self.overview_owns_input();
        if self.shell.settle_overview_transition() {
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
        self.overview_press = Some(OverviewPress {
            origin: self.input.pointer_location,
            hit: self.shell.overview_hit(self.input.pointer_location),
        });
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
        if delta.x * delta.x + delta.y * delta.y > 64.0 {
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
            self.toggle_overview();
        }
    }

    pub(crate) fn overview_withholds_keyboard(&self) -> bool {
        self.overview_owns_input()
            && !self.is_session_locked()
            && self.keyboard.current_focus().is_none()
    }
}
