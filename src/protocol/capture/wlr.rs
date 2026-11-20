use std::sync::atomic::{AtomicBool, Ordering};

use smithay::{
    backend::allocator::Fourcc,
    reexports::{
        wayland_protocols_wlr::screencopy::v1::server::{
            zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
            zwlr_screencopy_manager_v1::{self, ZwlrScreencopyManagerV1},
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
            backend::ClientId,
        },
    },
    utils::{Logical, Rectangle},
};

use sweets_ipc::{CaptureProtocol, CaptureSnapshot, CaptureTarget as ObservedTarget, OutputId};

use super::{CaptureBuffer, CaptureMode, CaptureRequest, CaptureTarget, State};
use crate::{capture::CAPTURE_BYTES_PER_PIXEL, protocol::unhandled};

pub(in crate::protocol::capture) use super::completion::WlrCompletion;

const VERSION: u32 = 3;
const MAX_WLR_FRAMES: usize = 32;

pub(in crate::protocol) struct WlrGlobalData;

pub(in crate::protocol) struct WlrManagerData {
    stream: u64,
    counted: bool,
}

pub(in crate::protocol) struct WlrFrameData {
    target: Option<CaptureTarget>,
    stream: u64,
    used: AtomicBool,
    counted: bool,
    generation: u64,
}

impl WlrFrameData {
    fn failed() -> Self {
        Self {
            target: None,
            stream: 0,
            used: AtomicBool::new(true),
            counted: false,
            generation: 0,
        }
    }
}

pub(in crate::protocol) fn create_global(display: &DisplayHandle) {
    display.create_global::<State, ZwlrScreencopyManagerV1, _>(VERSION, WlrGlobalData);
}

impl GlobalDispatch<ZwlrScreencopyManagerV1, WlrGlobalData> for State {
    fn bind(
        state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrScreencopyManagerV1>,
        _global_data: &WlrGlobalData,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let counted = state.capture_session_available();
        let stream = state.capture.next_stream();
        if counted {
            state.capture.wlr_manager_count += 1;
            state.capture.retain_wlr_stream(stream);
        }
        data_init.init(resource, WlrManagerData { stream, counted });
    }

    fn can_view(client: Client, _global_data: &WlrGlobalData) -> bool {
        super::super::security::client_may_use(
            &client,
            sweets_config::PermissionProtocol::Screencopy,
        )
    }
}

impl Dispatch<ZwlrScreencopyManagerV1, WlrManagerData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        manager: &ZwlrScreencopyManagerV1,
        request: zwlr_screencopy_manager_v1::Request,
        data: &WlrManagerData,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let (frame, target) = match request {
            zwlr_screencopy_manager_v1::Request::CaptureOutput {
                frame,
                overlay_cursor,
                output,
            } => (
                frame,
                state
                    .capture_output(&output)
                    .and_then(|output| CaptureTarget::full(&output, overlay_cursor != 0).ok()),
            ),
            zwlr_screencopy_manager_v1::Request::CaptureOutputRegion {
                frame,
                overlay_cursor,
                output,
                x,
                y,
                width,
                height,
            } => (
                frame,
                state.capture_output(&output).and_then(|output| {
                    CaptureTarget::region(
                        &output,
                        Rectangle::<i32, Logical>::new((x, y).into(), (width, height).into()),
                        overlay_cursor != 0,
                    )
                    .ok()
                }),
            ),
            zwlr_screencopy_manager_v1::Request::Destroy => return,
            _ => {
                unhandled::request(manager);
                return;
            }
        };

        if !data.counted {
            let frame = data_init.init(frame, WlrFrameData::failed());
            frame.failed();
            return;
        }
        let Some(target) = target else {
            let frame = data_init.init(frame, WlrFrameData::failed());
            frame.failed();
            return;
        };
        if state.capture.wlr_frame_count == MAX_WLR_FRAMES {
            let frame = data_init.init(frame, WlrFrameData::failed());
            frame.failed();
            return;
        }
        state.capture.wlr_frame_count += 1;
        state.capture.retain_wlr_stream(data.stream);
        let frame = data_init.init(
            frame,
            WlrFrameData {
                target: Some(target.clone()),
                stream: data.stream,
                used: AtomicBool::new(false),
                counted: true,
                generation: state.capture.generation,
            },
        );
        frame.buffer(
            smithay::reexports::wayland_server::protocol::wl_shm::Format::Xrgb8888,
            target.buffer_size.w as u32,
            target.buffer_size.h as u32,
            target.buffer_size.w as u32 * CAPTURE_BYTES_PER_PIXEL,
        );
        if frame.version() >= 3
            && state
                .capture_dma(&target.output_name)
                .is_some_and(|config| !config.xrgb_formats().is_empty())
        {
            frame.linux_dmabuf(
                Fourcc::Xrgb8888 as u32,
                target.buffer_size.w as u32,
                target.buffer_size.h as u32,
            );
            frame.buffer_done();
        } else if frame.version() >= 3 {
            frame.buffer_done();
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        _manager: &ZwlrScreencopyManagerV1,
        data: &WlrManagerData,
    ) {
        if data.counted {
            state.capture.wlr_manager_count = state.capture.wlr_manager_count.saturating_sub(1);
            state.capture.release_wlr_stream(data.stream);
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, WlrFrameData> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        frame: &ZwlrScreencopyFrameV1,
        request: zwlr_screencopy_frame_v1::Request,
        data: &WlrFrameData,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        if matches!(request, zwlr_screencopy_frame_v1::Request::Destroy) {
            return;
        }
        let Some(target) = &data.target else {
            frame.failed();
            return;
        };
        if data.generation != state.capture.generation || !state.capture.authorized() {
            frame.failed();
            return;
        }
        if data.used.swap(true, Ordering::AcqRel) {
            frame.post_error(
                zwlr_screencopy_frame_v1::Error::AlreadyUsed,
                "screencopy frame already used",
            );
            return;
        }
        let (resource, mode) = match request {
            zwlr_screencopy_frame_v1::Request::Copy { buffer } => (buffer, CaptureMode::Immediate),
            zwlr_screencopy_frame_v1::Request::CopyWithDamage { buffer } => {
                (buffer, CaptureMode::Damage(data.stream))
            }
            _ => {
                unhandled::request(frame);
                return;
            }
        };
        let buffer = match CaptureBuffer::from_resource(
            resource,
            target,
            state.capture_dma(&target.output_name),
        ) {
            Ok(buffer) => buffer,
            Err(error) => {
                frame.post_error(
                    zwlr_screencopy_frame_v1::Error::InvalidBuffer,
                    error.to_string(),
                );
                return;
            }
        };
        let completion = WlrCompletion {
            frame: frame.clone(),
            with_damage: matches!(mode, CaptureMode::Damage(_)),
            completed: false,
        };
        let request = CaptureRequest::wlr(target.clone(), buffer, completion, mode);
        if let Some(request) = state.queue_capture(request) {
            request.fail(false);
        } else if let CaptureMode::Damage(stream) = mode
            && let Some(entry) = state.capture.wlr_stream_references.0.get_mut(&stream)
            && entry.capture.as_ref().is_none_or(|capture| {
                matches!(&capture.target, ObservedTarget::Output(id) if id.0 != target.output_name)
            })
        {
            entry.capture = Some(CaptureSnapshot {
                id: stream,
                target: ObservedTarget::Output(OutputId(target.output_name.clone())),
                protocol: CaptureProtocol::WlrScreencopy,
                continuing: Some(true),
                pid: crate::protocol::client::client_pid(client),
            });
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        frame: &ZwlrScreencopyFrameV1,
        data: &WlrFrameData,
    ) {
        state.capture.remove_wlr_frame(frame);
        if data.counted {
            state.capture.wlr_frame_count = state.capture.wlr_frame_count.saturating_sub(1);
            state.capture.release_wlr_stream(data.stream);
        }
    }
}
