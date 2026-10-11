//! HDR output composition: the unchanged scene rendered into FP16, then
//! encoded to BT.2020 PQ; and surfaces with an image description, converted
//! to the scene's encoding while drawn

mod convert;
mod cursor;
mod element;
mod output;
mod program;

pub(crate) use convert::{
    ColorSurfaceElement, ConvertPrograms, conversion_tag, uniforms as conversion_uniforms,
};
pub(crate) use cursor::HdrCursorElement;
pub(crate) use element::HdrEncodeElement;
pub(crate) use output::{HdrComposition, HdrFrame, HdrOutputSpace};

#[cfg(test)]
mod tests;
