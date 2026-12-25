use std::io::{self, Write};

use sweets_ipc::SystemInfoSnapshot;

pub(crate) fn write(out: &mut dyn Write, info: &SystemInfoSnapshot) -> io::Result<()> {
    let build = &info.build;
    writeln!(out, "Sweets: {}", build.version)?;
    writeln!(
        out,
        "Commit: {} (modified: {})",
        build.revision.as_deref().unwrap_or("unknown"),
        optional_bool(build.modified)
    )?;
    writeln!(
        out,
        "Build: {} / {} / {}",
        build.profile, build.target, build.rustc
    )?;
    writeln!(out, "IPC: {}", build.protocol_version)?;
    writeln!(out, "Smithay: {}", build.smithay_revision)?;
    writeln!(
        out,
        "Smithay requested features: {}",
        build.smithay_features.join(", ")
    )?;
    if build.smithay_features_truncated {
        writeln!(out, "Smithay requested features: truncated")?;
    }
    writeln!(
        out,
        "OS: {}",
        info.os.distribution.as_deref().unwrap_or(&info.os.kernel)
    )?;
    writeln!(
        out,
        "OS ID/version: {} / {}",
        info.os.distribution_id.as_deref().unwrap_or("unknown"),
        info.os.distribution_version.as_deref().unwrap_or("unknown")
    )?;
    writeln!(
        out,
        "Kernel: {} {} ({})",
        info.os.kernel, info.os.kernel_release, info.os.architecture
    )?;
    let Some(runtime) = &info.runtime else {
        writeln!(
            out,
            "Session: unavailable (local executable report; no IPC connection)"
        )?;
        return Ok(());
    };
    write_runtime(out, runtime)
}

fn write_runtime(out: &mut dyn Write, runtime: &sweets_ipc::SystemRuntimeInfo) -> io::Result<()> {
    writeln!(
        out,
        "Backend: {} (rendering: {}, output override: {})",
        runtime.backend.kind,
        runtime.backend.rendering_active,
        runtime.backend.runtime_output_override
    )?;
    for graphics in &runtime.graphics {
        write_graphics(out, graphics)?;
    }
    for output in &runtime.outputs {
        write_output(out, output)?;
    }
    writeln!(
        out,
        "Truncated: GPUs {}, outputs {}",
        runtime.graphics_truncated, runtime.outputs_truncated
    )?;
    let sync = &runtime.explicit_sync;
    writeln!(
        out,
        "Explicit sync supported/effective: {}/{}; waits: {}/{}; registered/completed: {}/{}; degraded: {}",
        sync.supported,
        sync.effective,
        sync.pending_acquire_waits,
        sync.acquire_wait_limit,
        sync.waits_registered,
        sync.waits_completed,
        sync.degraded_failures
    )?;
    let config = &runtime.config;
    writeln!(
        out,
        "Config: {}; generation {}; accepted {}; reload pending: {}; last reload failed: {}",
        label(&config.origin),
        config.generation,
        config
            .accepted_generation
            .map_or_else(|| "none".into(), |value| value.to_string()),
        config.reload_pending,
        config.last_reload_failed
    )?;
    let xwayland = &runtime.xwayland;
    writeln!(
        out,
        "XWayland: {}; configured/effective: {}/{}; failures: {}; restart required: {}",
        label(&xwayland.lifecycle),
        xwayland.configured_enabled,
        xwayland.effective_enabled,
        xwayland.consecutive_failures,
        xwayland.restart_required
    )?;
    Ok(())
}

fn write_graphics(out: &mut dyn Write, graphics: &sweets_ipc::GraphicsInfo) -> io::Result<()> {
    writeln!(
        out,
        "GPU {}: {}",
        graphics.device,
        graphics.renderer.as_deref().unwrap_or("unknown")
    )?;
    writeln!(
        out,
        "  Vendor: {}; kernel driver: {}",
        graphics.vendor.as_deref().unwrap_or("unknown"),
        graphics.kernel_driver.as_deref().unwrap_or("unknown")
    )?;
    writeln!(
        out,
        "  GL: {}; EGL: {}; software: {}",
        graphics.gl_version.as_deref().unwrap_or("unknown"),
        graphics.egl_version,
        optional_bool(graphics.software)
    )?;
    writeln!(out, "  Outputs: {}", graphics.outputs.join(", "))?;
    Ok(())
}

fn write_output(out: &mut dyn Write, output: &sweets_ipc::SystemOutputInfo) -> io::Result<()> {
    writeln!(
        out,
        "Output {}: {} {}",
        output.connector, output.make, output.model
    )?;
    writeln!(
        out,
        "  {}x{} @ {:.3} Hz; scale {}; transform {}",
        output.current_mode.size.0,
        output.current_mode.size.1,
        f64::from(output.current_mode.refresh_millihertz) / 1000.0,
        output.scale,
        label(&output.transform)
    )?;
    writeln!(
        out,
        "  Enabled: {}; powered: {}; HDR supported/active: {}/{}",
        output.enabled, output.powered, output.hdr_supported, output.hdr
    )?;
    writeln!(
        out,
        "  Scanout: {}; SDR white: {} cd/m²",
        output.scanout_format.as_deref().unwrap_or("unknown"),
        output
            .sdr_brightness
            .map_or_else(|| "unknown".into(), |value| value.to_string())
    )?;
    writeln!(
        out,
        "  Adaptive sync supported/mode/active: {}/{}/{}",
        output.adaptive_sync_supported,
        label(&output.adaptive_sync_mode),
        output.adaptive_sync
    )?;
    Ok(())
}

fn optional_bool(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "true",
        Some(false) => "false",
        None => "unknown",
    }
}

fn label(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "unknown".into())
        .trim_matches('"')
        .to_owned()
}
