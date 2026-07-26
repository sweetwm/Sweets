mod mode;
mod native;
mod nested;

use smithay::{
    backend::allocator::dmabuf::Dmabuf,
    output::Output,
    utils::{Logical, Size},
    wayland::dmabuf::DmabufFeedback,
};

use crate::desktop::{OutputPlacement, OutputPlacementError, resolve_output_placements};

pub(crate) use mode::BackendMode;
pub(crate) use native::{NativeBackend, NativeDrmSource, NativeRenderStatus, NativeSources};
pub(crate) use nested::NestedBackend;

pub(crate) enum Backend {
    Nested(Box<NestedBackend>),
    Native(Box<NativeBackend>),
}

impl Backend {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Nested(_) => "nested",
            Self::Native(_) => "native",
        }
    }

    pub(crate) fn nested_mut(&mut self) -> Option<&mut NestedBackend> {
        match self {
            Self::Nested(backend) => Some(backend),
            Self::Native(_) => None,
        }
    }

    pub(crate) fn native_mut(&mut self) -> Option<&mut NativeBackend> {
        match self {
            Self::Nested(_) => None,
            Self::Native(backend) => Some(backend),
        }
    }

    pub(crate) fn request_redraw(&self) {
        if let Self::Nested(backend) = self {
            backend.request_redraw();
        }
    }

    pub(crate) fn set_clear_color(&mut self, clear_color: [f32; 4]) {
        match self {
            Self::Nested(backend) => backend.set_clear_color(clear_color),
            Self::Native(backend) => backend.set_clear_color(clear_color),
        }
    }

    pub(crate) fn dmabuf_feedback(&mut self) -> Option<DmabufFeedback> {
        match self {
            Self::Nested(backend) => backend.dmabuf_feedback(),
            Self::Native(backend) => backend.dmabuf_feedback(),
        }
    }

    pub(crate) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        match self {
            Self::Nested(backend) => backend.import_dmabuf(dmabuf),
            Self::Native(backend) => backend.import_dmabuf(dmabuf),
        }
    }

    pub(crate) fn resolve_output_placements(
        &self,
        rules: &[sweets_config::MonitorRule],
    ) -> Result<Vec<OutputPlacement>, OutputPlacementError> {
        let inputs = match self {
            Self::Nested(backend) => backend.placement_inputs(),
            Self::Native(backend) => backend.placement_inputs(),
        };
        resolve_output_placements(inputs, rules)
    }

    pub(crate) fn apply_output_placements(&mut self, placements: &[OutputPlacement]) -> bool {
        match self {
            Self::Nested(backend) => backend.apply_output_placements(placements),
            Self::Native(backend) => backend.apply_output_placements(placements),
        }
    }

    pub(crate) fn outputs(&self) -> Vec<(Output, Size<i32, Logical>)> {
        match self {
            Self::Nested(backend) => {
                vec![(backend.output().clone(), backend.logical_size())]
            }
            Self::Native(backend) => backend.outputs(),
        }
    }
}
