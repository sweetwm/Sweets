//! Pure colour math shared by the HDR renderer, no GL or Wayland types

pub(crate) mod description;
pub(crate) mod pq;
mod primaries;

pub(crate) use primaries::Primaries;
