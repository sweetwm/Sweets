use smithay::backend::input::InputTime;

use std::time::Duration;

use smithay::{
    input::pointer::CursorImageStatus,
    output::Output,
    reexports::wayland_server::{
        Resource,
        protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    },
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::session_lock::{
        LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
    },
};
use tracing::{debug, info, warn};

use crate::shell::{PointerTarget, SceneElement, SceneSurface};

use super::{LockPrune, LockRequest, output::configure_surface};
use crate::protocol::State;
use crate::protocol::binding_mode::BindingModeReset;
use crate::protocol::pointer_extensions::PointerSuspension;

impl State {
    pub(crate) fn session_lock_requested(&self) -> bool {
        self.session_lock.phase != super::LockPhase::Unlocked
    }

    pub(crate) fn is_session_locked(&self) -> bool {
        self.session_lock.is_secure()
    }

    pub(crate) fn take_session_lock_deadline(&mut self) -> Option<(u64, Duration)> {
        self.session_lock.take_deadline_request()
    }

    pub(crate) fn take_lock_notice_deadline(&mut self) -> Option<(u64, Duration)> {
        self.session_lock.take_notice_deadline()
    }

    pub(crate) fn handle_lock_notice_timeout(&mut self, generation: u64) {
        if self.session_lock.show_notice(generation) {
            info!("showing abandoned-lock notice on secure covers");
            self.redraw_requested = true;
        }
    }

    pub(crate) fn take_lock_notice_request(
        &mut self,
    ) -> Option<crate::notify::ModeIndicatorRequest> {
        if !self.session_lock.notice.wants_render() {
            return None;
        }
        let outputs = self
            .inset_output_specs()
            .into_iter()
            .map(|mut output| {
                output.top_inset = 0;
                output.bottom_inset = 0;
                output
            })
            .collect();
        self.session_lock.take_notice_render_request(outputs)
    }

    pub(crate) fn retry_lock_notice_render(&mut self) {
        self.session_lock.notice.retry_render();
    }

    pub(crate) fn apply_lock_notice_result(&mut self, result: crate::notify::ModeIndicatorResult) {
        self.redraw_requested |= self.session_lock.apply_notice_result(result);
    }

    pub(crate) fn take_lock_restart_attempt(&mut self) -> Option<u8> {
        self.session_lock.take_restart_attempt()
    }

    pub(crate) fn lock_notice_is_abandoned(&self) -> bool {
        self.session_lock.phase == super::LockPhase::Abandoned
    }

    pub(crate) fn arm_lock_restart_retry(&mut self) {
        self.session_lock.arm_restart_retry();
    }

    pub(crate) fn take_lock_restart_retry_deadline(&mut self) -> Option<(u64, Duration)> {
        self.session_lock.take_restart_retry_deadline()
    }

    pub(crate) fn handle_lock_restart_retry_timeout(&mut self, generation: u64) {
        if self.session_lock.accepts_restart_retry(generation) {
            self.restart_failed_locker();
        }
    }

    pub(crate) fn handle_session_lock_timeout(&mut self, generation: u64) {
        if self.session_lock.handle_timeout(generation) {
            info!("session-lock surface wait expired; switching to secure covers");
            self.enter_secure_lock();
        }
    }

    pub(crate) fn session_lock_output_presented(&mut self, output: &Output) {
        if self.session_lock.presented(output) {
            info!("confirmed session lock after every output presented securely");
        }
    }

    pub(crate) fn session_lock_output_power_changed(&mut self, output_name: &str, powered: bool) {
        if self.session_lock.output_power_changed(output_name, powered) {
            info!("confirmed session lock after powered-off outputs became secure");
        }
    }

    pub(crate) fn sync_session_lock_outputs(&mut self) {
        let active = self
            .outputs
            .iter()
            .map(|output| (output.output.clone(), output.size))
            .collect::<Vec<_>>();
        self.session_lock.sync_outputs(&active);
        self.session_lock.notice.outputs_changed();
        if self.session_lock.surfaces_ready() {
            self.enter_secure_lock();
        } else if self.session_lock.confirm_if_secure() {
            info!("confirmed session lock after output topology repair");
        }
    }

    pub(crate) fn handle_session_lock_commit(&mut self, surface: &WlSurface) -> bool {
        let owned = self
            .session_lock
            .outputs
            .iter()
            .filter_map(|output| output.surface.as_ref())
            .any(|lock| {
                crate::protocol::surface_state::surface_tree_contains(lock.wl_surface(), surface)
            });
        if !owned {
            return false;
        }
        debug!(
            ready = self.session_lock.surfaces_ready(),
            "session-lock surface committed"
        );
        if self.session_lock.clear_notice_after_surface_map() {
            info!("cleared abandoned-lock notice after replacement surface mapped");
        }
        if self.session_lock.surfaces_ready() {
            self.enter_secure_lock();
        }
        if self.session_lock.is_secure() {
            self.update_keyboard_focus();
            self.repair_pointer();
            self.redraw_requested = true;
        }
        true
    }

    pub(crate) fn session_lock_scene_elements(&self) -> Vec<SceneElement> {
        self.session_lock.scene_elements()
    }

    pub(crate) fn session_lock_scene_surfaces(&self) -> Vec<SceneSurface> {
        self.session_lock.scene_surfaces()
    }

    pub(crate) fn session_lock_surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<PointerTarget> {
        self.session_lock.surface_under(point)
    }

    pub(in crate::protocol) fn session_lock_owns_pointer_target(&self) -> bool {
        self.input.pointer_target_root.as_ref().is_some_and(|root| {
            self.session_lock.outputs.iter().any(|output| {
                output.surface.as_ref().is_some_and(|lock| {
                    lock.wl_surface().is_alive() && lock.wl_surface().id() == *root
                })
            })
        })
    }

    pub(crate) fn session_lock_focus_surface(&self) -> Option<WlSurface> {
        self.session_lock.focus_surface(self.input.pointer_location)
    }

    pub(crate) fn session_lock_surface_assignments(&self) -> Vec<(WlSurface, Option<String>)> {
        self.session_lock.surface_assignments()
    }

    pub(crate) fn prune_session_lock(&mut self) {
        match self.session_lock.prune_dead() {
            LockPrune::None => {}
            LockPrune::Cancelled => {
                info!("session-lock request disappeared before secure transition");
                self.redraw_requested = true;
            }
            LockPrune::Abandoned => {
                warn!("session locker disappeared; retaining opaque secure covers");
                self.restart_failed_locker();
                self.suspend_capture_for_lock();
                self.update_keyboard_focus();
                self.repair_pointer();
                self.redraw_requested = true;
            }
            LockPrune::SurfaceRemoved => {
                self.update_keyboard_focus();
                self.repair_pointer();
                self.redraw_requested = true;
            }
        }
    }

    fn enter_secure_lock(&mut self) {
        if !self.session_lock.begin_locking() {
            return;
        }
        self.ipc.pause_input_activity();
        self.shell.close_overview_for_lock();
        self.shell.hide_all_scratchpads();
        self.cancel_overview_click();
        info!("entering secure session-lock presentation");
        self.input.cancel_pending_shortcut_sequence();
        self.input.cancel_binding_hold();
        self.clear_quit_confirmation();
        self.cancel_quit_close_windows();
        self.reset_binding_mode(BindingModeReset::SessionLock);
        self.refresh_bindings_overlay(true);
        if self.discard_overlay_fades() {
            self.sync_layer_work_areas();
        }
        self.window_cycle = None;
        self.cancel_recent_windows(crate::switcher::SwitcherCancel::SessionLock);
        self.remember_current_keyboard_layout();
        self.suspend_pointer_interactions(PointerSuspension::SessionLock, InputTime::now());
        self.cancel_active_grabs();
        self.release_pointer_for_lock();
        self.release_virtual_keyboards_for_lock();
        self.set_cursor_image(CursorImageStatus::default_named());
        self.suspend_session_lock_input_method();
        self.suspend_capture_for_lock();
        self.restore_physical_keyboard_after_virtual("session-lock");
        let keyboard = self.keyboard.clone();
        keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
        self.update_keyboard_focus();
        self.repair_pointer();
        self.count_powered_off_outputs_as_secure();
        self.redraw_requested = true;
        if self.session_lock.confirm_if_secure() {
            info!("confirmed output-less session lock");
        }
    }

    fn count_powered_off_outputs_as_secure(&mut self) {
        let powered_off = self
            .session_lock
            .outputs
            .iter()
            .filter(|output| !self.output_is_powered(&output.output.name()))
            .map(|output| output.output.name())
            .collect::<Vec<_>>();
        for output_name in powered_off {
            let _ = self.session_lock.output_power_changed(&output_name, false);
        }
    }
}

impl SessionLockHandler for State {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock.manager
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        match self.session_lock.request(confirmation) {
            LockRequest::Waiting => {
                self.shell.hide_all_scratchpads();
                info!("waiting briefly for session-lock surfaces");
            }
            LockRequest::BeginSecure => self.enter_secure_lock(),
            LockRequest::Replaced => {
                info!("accepted replacement session locker over secure covers");
                self.count_powered_off_outputs_as_secure();
                if self.session_lock.confirm_if_secure() {
                    info!("confirmed replacement session locker");
                }
                self.update_keyboard_focus();
                self.repair_pointer();
                self.redraw_requested = true;
            }
            LockRequest::Rejected => {
                info!("rejected concurrent session-lock request");
            }
        }
    }

    fn unlock(&mut self) {
        if !self.session_lock.unlock() {
            warn!("ignored session unlock outside an active confirmed lock");
            return;
        }
        info!("unlocked session");
        self.set_cursor_image(CursorImageStatus::default_named());
        self.resume_capture_after_unlock();
        self.resume_session_lock_input_method();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::SessionLock, InputTime::now());
        self.redraw_requested = true;
    }

    fn new_surface(&mut self, surface: LockSurface, output_resource: WlOutput) {
        let Some(output) = Output::from_resource(&output_resource).filter(|output| {
            self.outputs
                .iter()
                .any(|registered| registered.output == *output)
        }) else {
            warn!("ignored session-lock surface for an inactive output");
            return;
        };
        if !self.session_lock.accepts_surface(&surface) {
            warn!("ignored session-lock surface from an unaccepted lock instance");
            return;
        }
        let Some(size) = self
            .outputs
            .iter()
            .find(|registered| registered.output == output)
            .map(|registered| registered.size)
        else {
            return;
        };
        configure_surface(&surface, &output, size);
        if !self.session_lock.set_surface(&output, surface) {
            return;
        }
        self.sync_surface_output_membership();
        if self.session_lock.surfaces_ready() {
            self.enter_secure_lock();
        }
        self.redraw_requested = true;
    }
}
