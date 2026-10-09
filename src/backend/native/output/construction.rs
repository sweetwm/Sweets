use super::*;

impl NativeOutput {
    pub(in crate::backend::native) fn new(
        device: &mut DrmDevice,
        gpu: &mut NativeGpu,
        candidate: ConnectorCandidate,
        scanout: (crtc::Handle, Mode),
        desired: &crate::backend::output_config::DesiredOutputState,
        mut initial: InitialOutputState,
        clear_color: [f32; 4],
    ) -> Result<Self, ScanoutError> {
        let previous = match (desired.hdr, initial.previous_color.take()) {
            (true, Some(previous)) => Some(previous),
            (true, None) => Some(
                PreviousColor::capture(device, candidate.handle, scanout.0, &candidate.name)
                    .map_err(|error| ScanoutError::Hdr(Box::new(error)))?,
            ),
            (false, _) => None,
        };
        let name = candidate.name.clone();
        let result = Self::construct(
            device,
            gpu,
            candidate,
            scanout,
            desired,
            initial,
            clear_color,
        );
        if let Some(previous) = previous {
            if let Err(source) = &result {
                tracing::debug!(output = name, %source, "refusing native HDR admission");
            }
            admission::admit(result, || previous.restore(device, &name))
        } else {
            result
        }
    }

    fn construct(
        device: &mut DrmDevice,
        gpu: &mut NativeGpu,
        candidate: ConnectorCandidate,
        scanout: (crtc::Handle, Mode),
        desired: &crate::backend::output_config::DesiredOutputState,
        initial: InitialOutputState,
        clear_color: [f32; 4],
    ) -> Result<Self, ScanoutError> {
        let (crtc, mode) = scanout;
        let scale = desired.scale;
        let transform = desired.transform;
        let capability = colorimetry::hdr_capability(device, device.is_atomic(), &candidate)
            .map_err(|error| ScanoutError::Hdr(Box::new(error)))?;
        let hdr = if desired.hdr {
            if capability.is_none() {
                return Err(ScanoutError::Hdr(Box::new(std::io::Error::other(
                    "HDR capability disappeared",
                ))));
            }
            let (renderer, _) = gpu.render_context();
            Some(
                crate::rendering::color::HdrComposition::new(
                    renderer,
                    crate::rendering::color::HdrOutputSpace {
                        mode_size: smithay::output::Mode::from(mode).size,
                        scale: scale.as_f64(),
                        transform: desired.smithay_transform(),
                    },
                )
                .map_err(|error| ScanoutError::Hdr(Box::new(error)))?,
            )
        } else {
            colorimetry::restore_sdr(device, candidate.handle, &candidate.name);
            None
        };
        rgb_range::apply_rgb_range(device, candidate.handle, &candidate.name, desired.rgb_range)?;
        let surface = device
            .create_surface(crtc, mode, &[candidate.handle])
            .map_err(ScanoutError::CreateSurface)?;
        let gbm = gpu.gbm();
        let renderer_formats = gpu.formats();
        let render_node = gpu.render_node();
        let allocator = GbmAllocator::new(
            gbm.clone(),
            GbmBufferFlags::SCANOUT | GbmBufferFlags::RENDERING,
        );
        let exporter = GbmFramebufferExporter::new(gbm.clone(), render_node.into());
        let output = initial.output.unwrap_or_else(|| create_output(&candidate));
        let output_mode = OutputMode::from(mode);
        let output_scale = Scale::Fractional(scale.as_f64());
        let output_transform = crate::backend::output_config::smithay_transform(transform);
        if output.current_mode() != Some(output_mode)
            || output.current_transform() != output_transform
            || output.current_scale().fractional_scale() != scale.as_f64()
        {
            output.change_current_state(
                Some(output_mode),
                Some(output_transform),
                Some(output_scale),
                None,
            );
        }
        output.set_preferred(output_mode);
        let mut compositor = DrmCompositor::new(
            OutputModeSource::Auto(output.downgrade()),
            surface,
            None,
            allocator,
            exporter,
            if desired.hdr {
                [Fourcc::Argb2101010, Fourcc::Abgr2101010]
            } else {
                SUPPORTED_COLOR_FORMATS
            },
            renderer_formats,
            device.cursor_size(),
            Some(gbm),
        )
        .map_err(|source| ScanoutError::Compositor(Box::new(source)))?;
        if let Some(capability) = capability.as_ref().filter(|_| desired.hdr) {
            compositor.clear().map_err(ScanoutError::Power)?;
            colorimetry::transition::apply_hdr(
                device,
                candidate.handle,
                crtc,
                &candidate.name,
                capability,
            )
            .map_err(|error| ScanoutError::Hdr(Box::new(error)))?;
        }
        let adaptive_sync_support = configure_adaptive_sync(
            &mut compositor,
            candidate.handle,
            desired.initial_adaptive_sync_enabled(),
        )?;
        let primary_plane_formats = compositor.surface().plane_info().formats.clone();
        let dmabuf_feedback = gpu.surface_feedback(device.device_id(), &primary_plane_formats)?;
        info!(
            output = candidate.name,
            swapchain_format = ?compositor.format(),
            primary_formats = primary_plane_formats.iter().count(),
            cursor_width = device.cursor_size().w,
            cursor_height = device.cursor_size().h,
            adaptive_sync_supported = adaptive_sync_support != VrrSupport::NotSupported,
            adaptive_sync_enabled = compositor.vrr_enabled(),
            "initialized DRM output planes"
        );

        let profiler = RenderProfiler::new(&output);
        let mut output = Self {
            name: candidate.name,
            connector: candidate.handle,
            mode,
            mode_preferred: desired.mode.preferred,
            crtc,
            scale,
            transform,
            adaptive_sync_mode: desired.adaptive_sync_mode,
            rgb_range: desired.rgb_range,
            hdr,
            color_signal: if desired.hdr {
                color::ColorSignal::Hdr
            } else {
                color::ColorSignal::Sdr
            },
            hdr_capability: capability,
            sdr_brightness: desired.sdr_brightness,
            logical_size: desired.logical_size().into(),
            output,
            scene_renderer: OutputSceneRenderer::new(),
            compositor,
            dmabuf_feedback,
            clear_color,
            global_background: clear_color,
            background_override: None,
            page_flip: PendingPageFlip::default(),
            redraw_pending: false,
            queue_recovery: QueueRecovery::default(),
            resume_requires_frame_discard: false,
            powered: initial.powered,
            render_config: initial.render_config,
            last_plane_policy_inputs: None,
            last_primary_scanout: None,
            last_hardware_cursor: None,
            display_frame_capture: None,
            display_frame_capture_logged: false,
            profiler,
        };
        if initial.powered {
            let cursor = CursorSnapshot {
                location: (0.0, 0.0).into(),
                image: smithay::input::pointer::CursorImageStatus::Hidden,
                theme: crate::cursor::CursorThemeSnapshot::empty(),
                dnd_icon: None,
            };
            let (renderer, views) = gpu.render_context();
            let first = output.render(renderer, views, &[], &cursor, false, false)?;
            if desired.hdr && first.outcome != RenderOutcome::Queued {
                return Err(ScanoutError::Hdr(Box::new(std::io::Error::other(
                    "initial HDR frame was not queued",
                ))));
            }
        } else {
            output.compositor.clear().map_err(ScanoutError::Power)?;
        }
        if output.hdr.is_some() {
            info!(output = output.name, format=?output.compositor.format(), sdr_white=output.sdr_brightness.value(),
                intermediate_format="ABGR16161616F", intermediate_bytes=u64::from(mode.size().0)*u64::from(mode.size().1)*8,
                metadata=?output.hdr_capability,
                width=output.output.current_mode().map(|mode| mode.size.w), height=output.output.current_mode().map(|mode| mode.size.h),
                "admitted native HDR output");
        }
        Ok(output)
    }
}
