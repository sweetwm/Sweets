#[cfg(target_os = "freebsd")]
mod freebsd;
#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "freebsd")]
pub(super) use freebsd::{Signal, Signals, install};
#[cfg(target_os = "linux")]
pub(super) use linux::{Signal, Signals, install};
