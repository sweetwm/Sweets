//! policy for Wayland requests Sweets has no handler for

use smithay::reexports::wayland_server::Resource;
use tracing::warn;

/// reports a request Sweets does not handle, so its dispatch arm can ignore it.
pub(crate) fn request<R: Resource>(resource: &R) {
    warn!(
        interface = R::interface().name,
        object = resource.id().protocol_id(),
        "ignoring a Wayland request Sweets does not handle; the protocol has \
         most likely gained a request in a Smithay revision bump"
    );
}
