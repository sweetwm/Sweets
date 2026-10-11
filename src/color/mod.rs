//! Pure colour math shared by the HDR renderer, no GL or Wayland types

pub(crate) mod pq;
mod primaries;

pub(crate) use primaries::Primaries;

/// BT.2408 reference white, used until monitor rules can set "sdr_brightness"
pub(crate) const SDR_WHITE: u16 = 203;
