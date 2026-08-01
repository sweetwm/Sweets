use std::{collections::BTreeSet, fs};

use calloop::LoopHandle;
use smithay::xwayland::XWaylandEvent;
use tracing::{info, warn};

use super::RuntimeState;

impl RuntimeState {
    pub(super) fn handle_xwayland_process_exit(
        &mut self,
        handle: &LoopHandle<'static, RuntimeState>,
    ) {
        self.xwayland.process_token = None;
        if matches!(
            self.xwayland.lifecycle,
            sweets_ipc::XWaylandRuntimeState::Disabled | sweets_ipc::XWaylandRuntimeState::Stopping
        ) {
            return;
        }
        warn!("XWayland process exited; removing X11 views");
        self.cancel_xdnd_pointer_bridge();
        self.compositor.x11_disconnected();
        self.processes.replace_x11_display(None);
        self.xwayland.crashed(handle);
    }

    pub(super) fn handle_xwayland_event(
        &mut self,
        event: XWaylandEvent,
        handle: &LoopHandle<'static, RuntimeState>,
    ) {
        match event {
            XWaylandEvent::Ready {
                x11_socket,
                display_number,
            } => {
                self.xwayland.ready(x11_socket, display_number);
                let Some((socket, client)) = self.xwayland.take_xwm_startup() else {
                    warn!("XWayland ready event lost its exact client or XWM socket");
                    self.xwayland.failed(handle);
                    return;
                };
                self.compositor.prepare_x11_client(&client);
                match smithay::xwayland::X11Wm::start_wm(
                    handle.clone(),
                    &self.display.handle(),
                    socket,
                    client,
                ) {
                    Ok(xwm) => {
                        self.compositor.install_xwm(xwm);
                        self.xwayland.xwm_started();
                        info!(display = %format_args!(":{display_number}"), "XWayland XWM is ready for managed X11 windows");
                    }
                    Err(error) => {
                        warn!(%error, "failed to start the XWayland window manager");
                        self.xwayland.failed(handle);
                    }
                }
            }
            XWaylandEvent::Error => {
                self.processes.replace_x11_display(None);
                self.xwayland.failed(handle);
            }
        }
    }
}

pub(super) fn direct_child_pids() -> BTreeSet<i32> {
    fs::read_to_string("/proc/thread-self/children")
        .ok()
        .into_iter()
        .flat_map(|children| {
            children
                .split_whitespace()
                .filter_map(|pid| pid.parse().ok())
                .collect::<Vec<_>>()
        })
        .collect()
}
