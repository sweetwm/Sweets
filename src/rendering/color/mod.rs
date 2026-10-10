//! HDR output composition: the unchanged scene rendered into FP16, then encoded to BT.2020 PQ.

mod element;
mod output;
mod program;

pub(crate) use element::HdrEncodeElement;
pub(crate) use output::{HdrComposition, HdrFrame, HdrOutputSpace};

#[cfg(test)]
mod tests;
