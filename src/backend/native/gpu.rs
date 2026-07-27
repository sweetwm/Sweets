use smithay::{
    backend::{
        allocator::{dmabuf::Dmabuf, format::FormatSet, gbm::GbmDevice},
        drm::{DrmDevice, DrmDeviceFd},
        egl::{EGLContext, EGLDevice, EGLDisplay},
        renderer::{ImportDma, gles::GlesRenderer},
    },
    wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder},
};
use tracing::debug;

use super::error::ScanoutError;
use crate::capture::CaptureDmaConfig;

pub(super) struct NativeGpu {
    gbm: GbmDevice<DrmDeviceFd>,
    renderer: GlesRenderer,
}

impl NativeGpu {
    pub(super) fn new(device: &DrmDevice) -> Result<Self, ScanoutError> {
        let gbm = GbmDevice::new(device.device_fd().clone())
            .map_err(|source| ScanoutError::Gbm(Box::new(source)))?;
        let egl_display = create_egl_display(gbm.clone())?;
        let egl_context =
            EGLContext::new(&egl_display).map_err(|source| ScanoutError::Egl(Box::new(source)))?;
        let renderer = create_gles_renderer(egl_context)?;
        Ok(Self { gbm, renderer })
    }

    pub(super) fn gbm(&self) -> GbmDevice<DrmDeviceFd> {
        self.gbm.clone()
    }

    pub(super) fn renderer(&mut self) -> &mut GlesRenderer {
        &mut self.renderer
    }

    pub(super) fn formats(&self) -> FormatSet {
        self.renderer.dmabuf_formats()
    }

    pub(super) fn feedback(&self) -> Result<DmabufFeedback, ScanoutError> {
        let device = EGLDevice::device_for_display(self.renderer.egl_context().display())
            .map_err(|source| ScanoutError::DmabufFeedback(Box::new(source)))?;
        let node = device
            .try_get_render_node()
            .map_err(|source| ScanoutError::DmabufFeedback(Box::new(source)))?
            .ok_or(ScanoutError::MissingRenderNode)?;
        DmabufFeedbackBuilder::new(node.dev_id(), self.formats())
            .build()
            .map_err(|source| ScanoutError::DmabufFeedback(Box::new(source)))
    }

    pub(super) fn capture_dma_config(&self) -> Option<CaptureDmaConfig> {
        let device = EGLDevice::device_for_display(self.renderer.egl_context().display()).ok()?;
        let node = device.try_get_render_node().ok().flatten()?;
        Some(CaptureDmaConfig {
            node,
            formats: self.formats(),
        })
    }

    pub(super) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        match self.renderer.import_dmabuf(dmabuf, None) {
            Ok(_) => true,
            Err(error) => {
                debug!(%error, "native renderer rejected DMA-BUF import");
                false
            }
        }
    }
}

#[allow(unsafe_code)]
fn create_egl_display(gbm: GbmDevice<DrmDeviceFd>) -> Result<EGLDisplay, ScanoutError> {
    // SAFETY: the session-owned GBM device remains alive with the renderer for
    // the entire EGL display lifetime.
    unsafe { EGLDisplay::new(gbm) }.map_err(|source| ScanoutError::Egl(Box::new(source)))
}

#[allow(unsafe_code)]
fn create_gles_renderer(context: EGLContext) -> Result<GlesRenderer, ScanoutError> {
    // SAFETY: EGL and GLES are created and used only on the compositor thread.
    unsafe { GlesRenderer::new(context) }.map_err(|source| ScanoutError::Renderer(Box::new(source)))
}
