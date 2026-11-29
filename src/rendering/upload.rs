//! uploads of compositor-owned memory buffers, and the diagnostic each owes

use std::cell::Cell;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                Kind,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
            },
            gles::{GlesError, GlesRenderer},
        },
    },
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
};
use tracing::{info, warn};

use crate::shell::{SceneMemory, SceneOverlay};

type MemoryElement = MemoryRenderBufferRenderElement<GlesRenderer>;

#[derive(Clone, Copy, Debug)]
enum UploadSubject {
    BackgroundArtwork,
    FillPixel,
    Overlay(SceneOverlay),
    Text,
}

impl UploadSubject {
    fn omitted(self) -> &'static str {
        match self {
            Self::BackgroundArtwork => "the desktop background artwork",
            Self::Text => "compositor text and icons",
            Self::FillPixel => "shaped borders, dims, shadows and rounded single-pixel surfaces",
            Self::Overlay(SceneOverlay::ConfigError) => "the configuration-error bar",
            Self::Overlay(SceneOverlay::ModeIndicator) => "the binding-mode indicator",
            Self::Overlay(SceneOverlay::QuitNotice) => "the quit confirmation notice",
            Self::Overlay(SceneOverlay::LockNotice) => "the abandoned-lock notice",
            Self::Overlay(SceneOverlay::Switcher) => "the window switcher",
            Self::Overlay(SceneOverlay::Bindings) => "the bindings overlay",
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct UploadLatch {
    failed: Cell<bool>,
}

impl UploadLatch {
    pub(super) fn background_artwork<T>(
        &self,
        result: Result<T, GlesError>,
    ) -> Result<T, GlesError> {
        self.observe(UploadSubject::BackgroundArtwork, None, result)
    }

    fn observe<T>(
        &self,
        subject: UploadSubject,
        output: Option<&str>,
        result: Result<T, GlesError>,
    ) -> Result<T, GlesError> {
        let failed = result.is_err();
        if self.failed.replace(failed) == failed {
            return result;
        }
        match &result {
            Err(error) => warn!(
                ?subject,
                output,
                %error,
                omitted = subject.omitted(),
                "uploading a compositor buffer failed; its elements are omitted until it succeeds"
            ),
            Ok(_) => info!(?subject, output, "uploading a compositor buffer recovered"),
        }
        result
    }
}

/// the one white pixel every shaped fill stretches over its rectangle
#[derive(Debug)]
pub(super) struct FillPixel {
    buffer: MemoryRenderBuffer,
    upload: UploadLatch,
}

impl FillPixel {
    pub(super) fn new() -> Self {
        Self {
            buffer: MemoryRenderBuffer::from_slice(
                &[255, 255, 255, 255],
                Fourcc::Argb8888,
                (1, 1),
                1,
                Transform::Normal,
                Some(vec![Rectangle::from_size((1, 1).into())]),
            ),
            upload: UploadLatch::default(),
        }
    }

    /// stretches the pixel over `size` at `location`
    ///
    /// a failure has already been logged when this returns it
    pub(super) fn element(
        &self,
        renderer: &mut GlesRenderer,
        location: Point<f64, Physical>,
        size: Size<i32, Logical>,
    ) -> Result<MemoryElement, GlesError> {
        let element = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            location,
            &self.buffer,
            None,
            Some(Rectangle::from_size((1.0, 1.0).into())),
            Some(size),
            Kind::Unspecified,
        );
        self.upload.observe(UploadSubject::FillPixel, None, element)
    }
}

/// one latch per overlay, so an overlay failing beside one that succeeds
/// cannot flip a shared latch, and log, on every frame
#[derive(Debug, Default)]
pub(super) struct OverlayUploads {
    config_error: UploadLatch,
    mode_indicator: UploadLatch,
    quit_notice: UploadLatch,
    lock_notice: UploadLatch,
    switcher: UploadLatch,
    bindings: UploadLatch,
}

impl OverlayUploads {
    pub(super) fn element(
        &self,
        renderer: &mut GlesRenderer,
        location: Point<f64, Physical>,
        memory: &SceneMemory,
        output: &str,
    ) -> Option<MemoryElement> {
        let latch = match memory.overlay {
            SceneOverlay::ConfigError => &self.config_error,
            SceneOverlay::ModeIndicator => &self.mode_indicator,
            SceneOverlay::QuitNotice => &self.quit_notice,
            SceneOverlay::LockNotice => &self.lock_notice,
            SceneOverlay::Switcher => &self.switcher,
            SceneOverlay::Bindings => &self.bindings,
        };
        let element = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            location,
            &memory.buffer,
            Some(memory.alpha),
            None,
            None,
            Kind::Unspecified,
        );
        latch
            .observe(
                UploadSubject::Overlay(memory.overlay),
                Some(output),
                element,
            )
            .ok()
    }
}

impl UploadLatch {
    pub(crate) fn text_element(
        &self,
        renderer: &mut GlesRenderer,
        location: Point<f64, Physical>,
        text: &crate::shell::text::SceneText,
        output: &str,
    ) -> Option<MemoryElement> {
        let result = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            location,
            &text.buffer,
            Some(text.alpha),
            None,
            None,
            Kind::Unspecified,
        );
        self.observe(UploadSubject::Text, Some(output), result).ok()
    }
}
