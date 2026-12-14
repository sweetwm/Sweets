use std::io;

use smithay::backend::{
    allocator::{
        Allocator, Buffer, Format, Fourcc, Modifier,
        format::{FormatSet, get_opaque},
        gbm::{GbmAllocator, GbmBuffer},
    },
    drm::{DrmDeviceFd, compositor::async_formats},
};
use tracing::debug;

use super::{SUPPORTED_COLOR_FORMATS, ScanoutCompositor};

#[derive(Debug)]
pub(super) struct SwapchainAllocator {
    gbm: GbmAllocator<DrmDeviceFd>,
    explicit: bool,
}

impl SwapchainAllocator {
    pub(super) fn ordinary(gbm: GbmAllocator<DrmDeviceFd>) -> Self {
        Self {
            gbm,
            explicit: false,
        }
    }
}

impl Allocator for SwapchainAllocator {
    type Buffer = GbmBuffer;
    type Error = io::Error;

    fn create_buffer(
        &mut self,
        width: u32,
        height: u32,
        fourcc: Fourcc,
        modifiers: &[Modifier],
    ) -> Result<Self::Buffer, Self::Error> {
        let buffer = self.gbm.create_buffer(width, height, fourcc, modifiers)?;
        // GBM can fall back to an implicit allocation when linear was requested.
        if self.explicit && !modifiers.contains(&Buffer::format(&buffer).modifier) {
            return Err(io::Error::other(
                "GBM returned a different swapchain modifier",
            ));
        }
        Ok(buffer)
    }
}

pub(super) struct SwapchainPreference {
    allocator: GbmAllocator<DrmDeviceFd>,
    pending: bool,
    ordinary: Option<(Fourcc, Vec<Modifier>)>,
}

impl SwapchainPreference {
    pub(super) fn new(allocator: GbmAllocator<DrmDeviceFd>, pending: bool) -> Self {
        Self {
            allocator,
            pending,
            ordinary: None,
        }
    }

    pub(super) fn schedule(&mut self) {
        self.pending = true;
    }

    pub(super) fn apply(
        &mut self,
        compositor: &mut ScanoutCompositor,
        renderable: &FormatSet,
        output: &str,
        allow_tearing: bool,
    ) -> bool {
        if !std::mem::take(&mut self.pending) || allow_tearing == self.ordinary.is_some() {
            return false;
        }
        if let Some((code, modifiers)) = &self.ordinary {
            let allocator = SwapchainAllocator::ordinary(self.allocator.clone());
            return match compositor.set_format(allocator, *code, modifiers.iter().copied()) {
                Ok(()) => {
                    self.ordinary = None;
                    debug!(output, "restored ordinary swapchain formats");
                    true
                }
                Err(error) => {
                    debug!(output, %error, "keeping current swapchain after ordinary allocation failed");
                    false
                }
            };
        }

        let surface = compositor.surface();
        let advertised = match async_formats(surface, surface.plane()) {
            Ok(Some(formats)) => formats,
            Ok(None) => {
                debug!(output, "primary plane does not advertise async formats");
                return false;
            }
            Err(error) => {
                debug!(output, %error, "could not read primary plane async formats");
                return false;
            }
        };
        let ordinary = (compositor.format(), compositor.modifiers().to_vec());
        let scanout = &surface.plane_info().formats;
        let candidates = SUPPORTED_COLOR_FORMATS.map(|code| {
            (
                code,
                compatible_modifiers(code, renderable, scanout, &advertised),
            )
        });
        for (code, modifiers) in candidates {
            if modifiers.is_empty() {
                continue;
            }
            let allocator = SwapchainAllocator {
                gbm: self.allocator.clone(),
                explicit: true,
            };
            match compositor.set_format(allocator, code, modifiers.iter().copied()) {
                Ok(()) => {
                    self.ordinary = Some(ordinary);
                    debug!(
                        output,
                        ?code,
                        ?modifiers,
                        "selected async-compatible swapchain formats"
                    );
                    return true;
                }
                Err(error) => {
                    debug!(output, ?code, ?modifiers, %error, "async-compatible swapchain allocation failed");
                }
            }
        }
        debug!(output, "keeping ordinary swapchain formats");
        false
    }
}

fn compatible_modifiers(
    code: Fourcc,
    renderable: &FormatSet,
    scanout: &FormatSet,
    advertised: &FormatSet,
) -> Vec<Modifier> {
    // Smithay exports the opaque FourCC only when the plane lacks the alpha FourCC.
    let scanout_code = if scanout.iter().any(|format| format.code == code) {
        code
    } else {
        get_opaque(code).unwrap_or(code)
    };
    scanout
        .intersection(advertised)
        .filter(|format| format.code == scanout_code && format.modifier != Modifier::Invalid)
        .filter(|format| {
            renderable.contains(&Format {
                code,
                modifier: format.modifier,
            })
        })
        .map(|format| format.modifier)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn async_modifiers_require_rendering_and_both_plane_lists() {
        let argb = |modifier| Format {
            code: Fourcc::Argb8888,
            modifier,
        };
        let wrong_fourcc = Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::I915_x_tiled,
        };
        let renderable = [
            argb(Modifier::Linear),
            argb(Modifier::Invalid),
            argb(Modifier::I915_x_tiled),
            argb(Modifier::I915_y_tiled),
        ]
        .into_iter()
        .collect();
        let scanout = [
            argb(Modifier::Linear),
            argb(Modifier::Invalid),
            argb(Modifier::I915_x_tiled),
            argb(Modifier::I915_y_tiled_ccs),
        ]
        .into_iter()
        .collect();
        let advertised = [
            argb(Modifier::Linear),
            argb(Modifier::Invalid),
            wrong_fourcc,
            argb(Modifier::I915_y_tiled),
            argb(Modifier::I915_y_tiled_ccs),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            compatible_modifiers(Fourcc::Argb8888, &renderable, &scanout, &advertised),
            [Modifier::Linear],
        );
    }

    #[test]
    fn opaque_only_plane_uses_the_exported_fourcc() {
        let argb = Format {
            code: Fourcc::Argb8888,
            modifier: Modifier::Linear,
        };
        let xrgb = Format {
            code: Fourcc::Xrgb8888,
            ..argb
        };
        let renderable = [argb].into_iter().collect();
        let plane = [xrgb].into_iter().collect();
        assert_eq!(
            compatible_modifiers(Fourcc::Argb8888, &renderable, &plane, &plane),
            [Modifier::Linear],
        );
    }
}
