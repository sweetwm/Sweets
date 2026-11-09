use sweets_ipc::SystemInfoSnapshot;

pub(crate) fn print(info: &SystemInfoSnapshot) {
    let build = &info.build;
    println!("Sweets: {}", build.version);
    println!(
        "Commit: {} (modified: {})",
        build.revision.as_deref().unwrap_or("unknown"),
        optional_bool(build.modified)
    );
    println!(
        "Build: {} / {} / {}",
        build.profile, build.target, build.rustc
    );
    println!("IPC: {}", build.protocol_version);
    println!("Smithay: {}", build.smithay_revision);
    println!(
        "Smithay requested features: {}",
        build.smithay_features.join(", ")
    );
    if build.smithay_features_truncated {
        println!("Smithay requested features: truncated");
    }
    println!(
        "OS: {}",
        info.os.distribution.as_deref().unwrap_or(&info.os.kernel)
    );
    println!(
        "OS ID/version: {} / {}",
        info.os.distribution_id.as_deref().unwrap_or("unknown"),
        info.os.distribution_version.as_deref().unwrap_or("unknown")
    );
    println!(
        "Kernel: {} {} ({})",
        info.os.kernel, info.os.kernel_release, info.os.architecture
    );
    let Some(runtime) = &info.runtime else {
        println!("Session: unavailable (local executable report; no IPC connection)");
        return;
    };
    print_runtime(runtime);
}

fn print_runtime(runtime: &sweets_ipc::SystemRuntimeInfo) {
    println!(
        "Backend: {} (rendering: {}, output override: {})",
        runtime.backend.kind,
        runtime.backend.rendering_active,
        runtime.backend.runtime_output_override
    );
    for graphics in &runtime.graphics {
        print_graphics(graphics);
    }
    for output in &runtime.outputs {
        print_output(output);
    }
    println!(
        "Truncated: GPUs {}, outputs {}",
        runtime.graphics_truncated, runtime.outputs_truncated
    );
    let sync = &runtime.explicit_sync;
    println!(
        "Explicit sync supported/effective: {}/{}; waits: {}/{}; registered/completed: {}/{}; degraded: {}",
        sync.supported,
        sync.effective,
        sync.pending_acquire_waits,
        sync.acquire_wait_limit,
        sync.waits_registered,
        sync.waits_completed,
        sync.degraded_failures
    );
    let config = &runtime.config;
    println!(
        "Config: {}; generation {}; accepted {}; reload pending: {}; last reload failed: {}",
        label(&config.origin),
        config.generation,
        config
            .accepted_generation
            .map_or_else(|| "none".into(), |value| value.to_string()),
        config.reload_pending,
        config.last_reload_failed
    );
    let xwayland = &runtime.xwayland;
    println!(
        "XWayland: {}; configured/effective: {}/{}; failures: {}; restart required: {}",
        label(&xwayland.lifecycle),
        xwayland.configured_enabled,
        xwayland.effective_enabled,
        xwayland.consecutive_failures,
        xwayland.restart_required
    );
}

fn print_graphics(graphics: &sweets_ipc::GraphicsInfo) {
    println!(
        "GPU {}: {}",
        graphics.device,
        graphics.renderer.as_deref().unwrap_or("unknown")
    );
    println!(
        "  Vendor: {}; kernel driver: {}",
        graphics.vendor.as_deref().unwrap_or("unknown"),
        graphics.kernel_driver.as_deref().unwrap_or("unknown")
    );
    println!(
        "  GL: {}; EGL: {}; software: {}",
        graphics.gl_version.as_deref().unwrap_or("unknown"),
        graphics.egl_version,
        optional_bool(graphics.software)
    );
    println!("  Outputs: {}", graphics.outputs.join(", "));
}

fn print_output(output: &sweets_ipc::SystemOutputInfo) {
    println!(
        "Output {}: {} {}",
        output.connector, output.make, output.model
    );
    println!(
        "  {}x{} @ {:.3} Hz; scale {}; transform {}",
        output.current_mode.size.0,
        output.current_mode.size.1,
        f64::from(output.current_mode.refresh_millihertz) / 1000.0,
        output.scale,
        label(&output.transform)
    );
    println!(
        "  Enabled: {}; powered: {}; HDR supported/active: {}/{}",
        output.enabled, output.powered, output.hdr_supported, output.hdr
    );
    println!(
        "  Scanout: {}; SDR white: {} cd/m²",
        output.scanout_format.as_deref().unwrap_or("unknown"),
        output
            .sdr_brightness
            .map_or_else(|| "unknown".into(), |value| value.to_string())
    );
    println!(
        "  Adaptive sync supported/mode/active: {}/{}/{}",
        output.adaptive_sync_supported,
        label(&output.adaptive_sync_mode),
        output.adaptive_sync
    );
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
