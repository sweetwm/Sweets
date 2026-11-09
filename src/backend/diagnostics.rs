use std::ffi::CStr;

use smithay::backend::{
    egl::EGLDevice,
    renderer::{gles::GlesRenderer, gles::ffi},
};
use sweets_ipc::GraphicsInfo;
use tracing::debug;

use crate::system_info::text;

/// called at renderer creation. Query handlers only clone these cached strings
pub(super) fn collect(renderer: &mut GlesRenderer, label: &str) -> GraphicsInfo {
    let display = renderer.egl_context().display();
    let (major, minor) = display.get_egl_version();
    let mut info = GraphicsInfo {
        device: text(label),
        egl_version: format!("{major}.{minor}"),
        software: EGLDevice::device_for_display(display)
            .ok()
            .map(|device| device.is_software()),
        ..GraphicsInfo::default()
    };
    match renderer.with_context(|gl| {
        [ffi::VENDOR, ffi::RENDERER, ffi::VERSION].map(|name| {
            // SAFETY: with_context made this renderer's context current. These
            // three core GetString names return null or a driver-owned NUL-terminated
            // string, valid for the context lifetime. Copy it before leaving here,
            // no GL state is changed and no pointer escapes the callback.
            #[expect(
                unsafe_code,
                reason = "GL strings are copied from the current live context"
            )]
            unsafe {
                let pointer = gl.GetString(name).cast::<std::ffi::c_char>();
                (!pointer.is_null()).then(|| text(&CStr::from_ptr(pointer).to_string_lossy()))
            }
        })
    }) {
        Ok([vendor, renderer, version]) => {
            info.vendor = vendor;
            info.renderer = renderer;
            info.gl_version = version;
        }
        Err(error) => debug!(%error, "graphics identification is unavailable"),
    }
    info
}
