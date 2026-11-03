#[cfg(target_os = "freebsd")]
mod freebsd;

#[cfg(target_os = "freebsd")]
pub(super) use freebsd::UdevBackend;
#[cfg(not(target_os = "freebsd"))]
pub(super) use smithay::backend::udev::UdevBackend;
