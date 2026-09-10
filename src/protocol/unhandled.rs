//! Policy for Wayland requests Sweets has no handler for

use smithay::reexports::wayland_server::Resource;
use tracing::warn;

/// Reports a request Sweets does not handle, so its dispatch arm can ignore it.
///
/// Every `wayland-server` request enum is `#[non_exhaustive]`, so each dispatch
/// match needs a catch-all arm. No client can reach one today: both the pure
/// Rust and the libwayland backends look the opcode up in the generated
/// interface's request table and disconnect the client when it is absent, so
/// the request never reaches dispatch at all. The arm becomes live the moment
/// a Smithay revision regenerates a protocol Sweets implements and that
/// protocol has gained a request
pub(crate) fn request<R: Resource>(resource: &R) {
    warn!(
        interface = R::interface().name,
        object = resource.id().protocol_id(),
        "ignoring a Wayland request Sweets does not handle; the protocol has \
         most likely gained a request in a Smithay revision bump"
    );
}
