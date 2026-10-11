//! the HDR render path on one native output

use smithay::{
    backend::{allocator::Fourcc, drm::DrmDevice, renderer::gles::GlesRenderer},
    reexports::drm::control::{Device as ControlDevice, Mode, crtc},
    utils::Transform,
};
use tracing::info;

use super::super::{device::identity_gamma, error::ScanoutError};
use crate::rendering::color::{HdrComposition, HdrOutputSpace};

/// the 8-bit order, in 10 bits; Smithay falls back to the opaque variants itself
pub(super) const SWAPCHAIN_FORMATS: [Fourcc; 2] = [Fourcc::Argb2101010, Fourcc::Abgr2101010];

pub(super) fn space(mode: Mode, scale: f64, transform: Transform) -> HdrOutputSpace {
    HdrOutputSpace {
        mode_size: smithay::output::Mode::from(mode).size,
        scale,
        transform,
    }
}

/// compiles and preflights the encoder before anything touches KMS
pub(super) fn composition(
    renderer: &mut GlesRenderer,
    output: &str,
    space: HdrOutputSpace,
    sdr_brightness: sweets_config::SdrBrightness,
) -> Result<HdrComposition, ScanoutError> {
    let composition = HdrComposition::new(renderer, space)
        .map_err(|source| ScanoutError::Hdr(Box::new(source)))?;
    let size = space.scene_size();
    info!(
        output,
        intermediate = "ABGR16161616F",
        width = size.w,
        height = size.h,
        intermediate_bytes = i64::from(size.w) * i64::from(size.h) * 8,
        sdr_white = sdr_brightness.nits(),
        "enabled HDR rendering"
    );
    Ok(composition)
}

/// another DRM master's ramp would bend the PQ signal, so HDR starts from identity
pub(super) fn neutral_gamma(device: &DrmDevice, crtc: crtc::Handle) -> Result<(), ScanoutError> {
    let failed = |source: std::io::Error| ScanoutError::NeutralGamma(Box::new(source));
    let size = device.get_crtc(crtc).map_err(failed)?.gamma_length();
    let Ok(size) = usize::try_from(size) else {
        return Ok(());
    };
    if size == 0 {
        return Ok(());
    }
    let ramp = identity_gamma(size);
    let (red, remaining) = ramp.split_at(size);
    let (green, blue) = remaining.split_at(size);
    device.set_gamma(crtc, red, green, blue).map_err(failed)
}
