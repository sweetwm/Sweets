mod mode;
mod native;
mod nested;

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
}
