use std::rc::Rc;

use smithay::{
    backend::{
        allocator::{dmabuf::Dmabuf, format::FormatSet, gbm::GbmDevice},
        drm::{DrmDevice, DrmDeviceFd, DrmNode},
        egl::{EGLContext, EGLDevice, EGLDisplay},
        renderer::{ImportDma, gles::GlesRenderer},
    },
    reexports::{
        rustix::fs::Dev,
        wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags,
    },
    wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder},
};
use tracing::{debug, info};

use super::error::ScanoutError;
use crate::{capture::CaptureDmaConfig, rendering::SceneSnapshotCache};

pub(super) struct NativeGpu {
    gbm: GbmDevice<DrmDeviceFd>,
    renderer: GlesRenderer,
    render_node: DrmNode,
    // Snapshot textures are renderer-context resources. Every output rendered
    // by this GLES instance must see the same stable-source cache.
    scene_snapshots: Rc<SceneSnapshotCache>,
}

#[derive(Clone)]
pub(crate) struct SurfaceDmabufFeedback {
    pub(crate) render: DmabufFeedback,
    pub(crate) scanout: DmabufFeedback,
}

impl NativeGpu {
    pub(super) fn new(device: &DrmDevice) -> Result<Self, ScanoutError> {
        let gbm = GbmDevice::new(device.device_fd().clone())
            .map_err(|source| ScanoutError::Gbm(Box::new(source)))?;
        let egl_display = create_egl_display(gbm.clone())?;
        let egl_context =
            EGLContext::new(&egl_display).map_err(|source| ScanoutError::Egl(Box::new(source)))?;
        let renderer = create_gles_renderer(egl_context)?;
        let render_node = renderer_node(&renderer)?;
        Ok(Self {
            gbm,
            renderer,
            render_node,
            scene_snapshots: Rc::new(SceneSnapshotCache::new()),
        })
    }

    pub(super) fn gbm(&self) -> GbmDevice<DrmDeviceFd> {
        self.gbm.clone()
    }

    pub(super) fn renderer(&mut self) -> &mut GlesRenderer {
        &mut self.renderer
    }

    pub(super) fn snapshot_cache(&self) -> Rc<SceneSnapshotCache> {
        Rc::clone(&self.scene_snapshots)
    }

    pub(super) fn formats(&self) -> FormatSet {
        self.renderer.dmabuf_formats()
    }

    pub(super) fn feedback(&self) -> Result<DmabufFeedback, ScanoutError> {
        DmabufFeedbackBuilder::new(self.render_node.dev_id(), self.formats())
            .build()
            .map_err(|source| ScanoutError::DmabufFeedback(Box::new(source)))
    }

    pub(super) fn surface_feedback(
        &self,
        scanout_device: Dev,
        primary_plane_formats: &FormatSet,
    ) -> Result<SurfaceDmabufFeedback, ScanoutError> {
        let render_formats = self.formats();
        let scanout_formats = primary_plane_formats
            .intersection(&render_formats)
            .copied()
            .collect::<Vec<_>>();
        let builder = DmabufFeedbackBuilder::new(self.render_node.dev_id(), render_formats);
        let scanout = builder
            .clone()
            .add_preference_tranche(
                scanout_device,
                TrancheFlags::Scanout,
                scanout_formats.iter().copied(),
                4_u32..=6,
            )
            .build()
            .map_err(|source| ScanoutError::DmabufFeedback(Box::new(source)))?;
        let render = builder
            .build()
            .map_err(|source| ScanoutError::DmabufFeedback(Box::new(source)))?;
        info!(
            render_formats = self.formats().iter().count(),
            primary_scanout_formats = scanout_formats.len(),
            "prepared per-output DMA-BUF feedback"
        );
        Ok(SurfaceDmabufFeedback { render, scanout })
    }

    pub(super) fn capture_dma_config(&self) -> Option<CaptureDmaConfig> {
        Some(CaptureDmaConfig {
            node: self.render_node,
            formats: self.formats(),
        })
    }

    pub(super) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        match self.renderer.import_dmabuf(dmabuf, None) {
            Ok(_) => {
                dmabuf.set_node(self.render_node);
                true
            }
            Err(error) => {
                debug!(%error, "native renderer rejected DMA-BUF import");
                false
            }
        }
    }

    pub(super) fn render_node(&self) -> DrmNode {
        self.render_node
    }
}

fn renderer_node(renderer: &GlesRenderer) -> Result<DrmNode, ScanoutError> {
    let device = EGLDevice::device_for_display(renderer.egl_context().display())
        .map_err(|source| ScanoutError::DmabufFeedback(Box::new(source)))?;
    device
        .try_get_render_node()
        .map_err(|source| ScanoutError::DmabufFeedback(Box::new(source)))?
        .ok_or(ScanoutError::MissingRenderNode)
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
