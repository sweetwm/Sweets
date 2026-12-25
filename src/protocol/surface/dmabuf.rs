use smithay::{
    backend::allocator::dmabuf::Dmabuf,
    wayland::dmabuf::{DmabufFeedback, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
};
use tracing::debug;

use super::State;

const PENDING_IMPORT_LIMIT: usize = 64;

pub(crate) struct PendingDmabufImport {
    pub(crate) dmabuf: Dmabuf,
    pub(crate) notifier: ImportNotifier,
}

impl State {
    /// lets HDR clients submit 10-bit and FP16 shared-memory buffers
    pub(crate) fn advertise_shm_formats(
        &mut self,
        formats: Vec<smithay::reexports::wayland_server::protocol::wl_shm::Format>,
    ) {
        tracing::info!(
            count = formats.len(),
            "advertising shared-memory formats the renderer imports"
        );
        tracing::debug!(?formats, "shared-memory formats");
        self.shm.update_formats(formats.iter().copied());
        self.shm_formats = formats;
    }

    pub(crate) fn install_dmabuf_global(&mut self, feedback: &DmabufFeedback) {
        let global = self
            .dmabuf
            .create_global_with_default_feedback::<Self>(&self.display_handle, feedback);
        self.dmabuf_global = Some(global);
    }

    pub(crate) fn update_dmabuf_feedback(&mut self, feedback: &DmabufFeedback) {
        if let Some(global) = &self.dmabuf_global {
            self.dmabuf.set_default_feedback(global, feedback);
        }
    }

    pub(crate) fn take_pending_dmabuf_imports(&mut self) -> Vec<PendingDmabufImport> {
        std::mem::take(&mut self.pending_dmabuf_imports)
    }
}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        dmabuf: Dmabuf,
        notifier: ImportNotifier,
    ) {
        if self.pending_dmabuf_imports.len() == PENDING_IMPORT_LIMIT {
            debug!("rejected DMA-BUF import because the bounded queue is full");
            notifier.failed();
            return;
        }
        self.pending_dmabuf_imports
            .push(PendingDmabufImport { dmabuf, notifier });
    }
}
