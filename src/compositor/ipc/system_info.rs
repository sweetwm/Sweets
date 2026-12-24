use sweets_ipc::{
    BackendSnapshot, ExplicitSyncSnapshot, SystemConfigInfo, SystemInfoSnapshot, SystemOutputInfo,
    SystemRuntimeInfo, SystemXWaylandInfo,
};

use crate::{backend::OutputHeadSnapshot, system_info::text};

use super::{
    State,
    snapshots::{adaptive_sync_mode, format_name, mode_snapshot, transform},
};

impl State {
    pub(super) fn ipc_system_info(&self) -> SystemInfoSnapshot {
        let mut report = self.system_info.clone();
        let heads = self.output_management_snapshot();
        let outputs: Vec<_> = heads
            .iter()
            .take(sweets_ipc::MAX_OUTPUTS)
            .map(output_info)
            .collect();
        let (mut graphics, mut graphics_truncated) = self.backend.graphics_info();
        if self.backend.name() != "native" {
            for renderer in &mut graphics {
                renderer.outputs = outputs
                    .iter()
                    .map(|output| output.connector.clone())
                    .collect();
            }
        }
        // bound all associations together, not MAX_OUTPUTS for every GPU
        let mut remaining = sweets_ipc::MAX_OUTPUTS;
        for renderer in &mut graphics {
            graphics_truncated |= renderer.outputs.len() > remaining;
            renderer.outputs.truncate(remaining);
            remaining -= renderer.outputs.len();
        }
        let config = self
            .active_config
            .ipc_snapshot(self.config_watcher.ipc_snapshot());
        let xwayland = self.xwayland.snapshot(
            self.active_config.current().xwayland().enabled(),
            self.x11_window_counts(),
        );
        report.runtime = Some(SystemRuntimeInfo {
            backend: self.ipc_backend(),
            explicit_sync: self.ipc_explicit_sync(),
            graphics,
            graphics_truncated,
            outputs,
            outputs_truncated: heads.len() > sweets_ipc::MAX_OUTPUTS,
            config: SystemConfigInfo {
                origin: config.origin,
                generation: config.generation,
                accepted_generation: config.accepted_generation,
                reload_pending: config.reload_pending,
                last_reload_failed: self.active_config.ipc_reload_event().failed,
            },
            xwayland: SystemXWaylandInfo {
                configured_enabled: xwayland.configured_enabled,
                effective_enabled: xwayland.effective_enabled,
                lifecycle: xwayland.lifecycle,
                consecutive_failures: xwayland.consecutive_failures,
                restart_required: xwayland.restart_required,
            },
        });
        report
    }

    pub(super) fn ipc_backend(&self) -> BackendSnapshot {
        BackendSnapshot {
            kind: self.backend.name().to_owned(),
            rendering_active: self.backend.rendering_active(),
            runtime_output_override: self.backend.has_runtime_monitor_override(),
        }
    }

    pub(super) fn ipc_explicit_sync(&self) -> ExplicitSyncSnapshot {
        let snapshot = self.explicit_sync_snapshot();
        ExplicitSyncSnapshot {
            supported: snapshot.supported,
            effective: snapshot.effective,
            pending_acquire_waits: snapshot.pending_acquire_waits as u16,
            acquire_wait_limit: snapshot.acquire_wait_limit as u16,
            waits_registered: snapshot.waits_registered,
            waits_completed: snapshot.waits_completed,
            degraded_failures: snapshot.degraded_failures,
        }
    }
}

fn output_info(snapshot: &OutputHeadSnapshot) -> SystemOutputInfo {
    SystemOutputInfo {
        connector: text(&snapshot.name),
        make: text(&snapshot.make),
        model: text(&snapshot.model),
        enabled: snapshot.enabled,
        powered: snapshot.powered,
        current_mode: mode_snapshot(snapshot.current_mode),
        scale: snapshot.scale.as_f64(),
        transform: transform(snapshot.transform),
        hdr_supported: snapshot.hdr_supported,
        hdr: snapshot.hdr,
        sdr_brightness: snapshot.hdr.then(|| snapshot.sdr_brightness.nits()),
        scanout_format: snapshot.scanout_format.map(format_name),
        adaptive_sync_supported: snapshot.adaptive_sync_supported,
        adaptive_sync_mode: adaptive_sync_mode(snapshot.adaptive_sync_mode),
        adaptive_sync: snapshot.adaptive_sync,
    }
}
