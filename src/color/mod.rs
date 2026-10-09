mod output;
pub(crate) mod pq;
mod primaries;

pub(crate) use output::HdrCapability;
pub(crate) use primaries::Primaries;

pub(crate) const SDR_WHITE: u16 = sweets_config::SdrBrightness::DEFAULT.value();
