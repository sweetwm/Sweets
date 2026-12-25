//! checks the file a client wants clipboard or drag data written to

use std::{
    ffi::{CStr, c_char, c_int, c_uint, c_void},
    os::fd::{FromRawFd, IntoRawFd, OwnedFd},
};

use smithay::reexports::wayland_server::DisplayHandle;
use tracing::warn;

use super::client_file::local_client_file;

/// `struct wl_protocol_logger_message`
#[repr(C)]
struct LoggedMessage {
    _resource: *mut c_void,
    _opcode: c_int,
    message: *const MessageKind,
    arguments_count: c_int,
    arguments: *mut Argument,
}

/// the start of `struct wl_message`
#[repr(C)]
struct MessageKind {
    name: *const c_char,
    signature: *const c_char,
}

/// `union wl_argument`
#[repr(C)]
union Argument {
    file: c_int,
    _pointer: *const c_void,
}

const REQUEST: c_uint = 0;

type Logger = unsafe extern "C" fn(*mut c_void, c_uint, *const LoggedMessage);

#[expect(unsafe_code, reason = "wayland-sys does not declare this function")]
#[link(name = "wayland-server")]
unsafe extern "C" {
    fn wl_display_add_protocol_logger(
        display: *mut c_void,
        logger: Logger,
        user_data: *mut c_void,
    ) -> *mut c_void;
}

/// Smithay closes the file of a `receive` request on the event loop, and `libwayland` does the
/// same with the copy it sends to the source. So a file that could stall is swapped before
/// either sees it. A protocol logger runs just before the request is dispatched, with the
/// arguments the handler gets next
pub(super) fn guard(display: &DisplayHandle) {
    let display = display.backend_handle().display_ptr().cast();
    #[expect(unsafe_code, reason = "FFI; the invariant is stated below")]
    // SAFETY: the display is alive, the callback matches `wl_protocol_logger_func_t` and
    // needs no user data. The logger lives as long as the display.
    let logger =
        unsafe { wl_display_add_protocol_logger(display, check_request, std::ptr::null_mut()) };
    if logger.is_null() {
        warn!("cannot check the files of clipboard requests");
    }
}

#[expect(unsafe_code, reason = "FFI; the invariants are stated below")]
unsafe extern "C" fn check_request(
    _user_data: *mut c_void,
    direction: c_uint,
    logged: *const LoggedMessage,
) {
    // SAFETY: libwayland passes a valid message with NUL-terminated strings.
    let (logged, name, signature) = unsafe {
        let logged = &*logged;
        let kind = &*logged.message;
        (
            logged,
            CStr::from_ptr(kind.name),
            CStr::from_ptr(kind.signature),
        )
    };
    // the clipboard, primary-selection, drag and both data-control offers share this shape
    if direction != REQUEST
        || name != c"receive"
        || signature != c"sh"
        || logged.arguments_count != 2
    {
        return;
    }
    // SAFETY: "sh" makes the second argument a file. The arguments are part of libwayland's
    // heap-allocated closure, which nothing else uses during this call. The closure owns the
    // file until the handler takes it, so it is taken here and an owned one is put back.
    unsafe {
        let argument = logged.arguments.add(1);
        let file = OwnedFd::from_raw_fd((*argument).file);
        (*argument).file = writable(file).into_raw_fd();
    }
}

/// a refused file becomes a pipe nobody reads, as if the client had stopped reading
fn writable(file: OwnedFd) -> OwnedFd {
    let Ok((_, unread)) = std::io::pipe() else {
        // nothing could replace the file
        return file;
    };
    local_client_file(file).unwrap_or_else(|error| {
        warn!(%error, "refused the file of a clipboard request");
        unread.into()
    })
}

#[cfg(test)]
mod tests {
    use std::{
        fs::File,
        io::{IoSlice, Read, Write},
        os::{
            fd::{AsRawFd, OwnedFd},
            unix::net::UnixStream,
        },
        sync::Arc,
    };

    use nix::sys::socket::{ControlMessage, MsgFlags, sendmsg};
    use smithay::reexports::wayland_server::{
        Client, DataInit, Dispatch, Display, DisplayHandle, Resource,
        protocol::wl_data_offer::{Request, WlDataOffer},
    };

    /// keeps the file its handler was given
    #[derive(Default)]
    struct Handler(Option<OwnedFd>);

    impl Dispatch<WlDataOffer, ()> for Handler {
        fn request(
            state: &mut Self,
            _: &Client,
            _: &WlDataOffer,
            request: Request,
            _: &(),
            _: &DisplayHandle,
            _: &mut DataInit<'_, Self>,
        ) {
            if let Request::Receive { mime_type, fd } = request {
                assert_eq!(mime_type, "a/b");
                state.0 = Some(fd);
            }
        }
    }

    /// what the handler gets when a client asks for clipboard data in `file`
    fn handled(file: &impl AsRawFd) -> File {
        let mut display = Display::<Handler>::new().expect("private Wayland display");
        super::guard(&display.handle());
        let (socket, peer) = UnixStream::pair().expect("test socket pair");
        let mut handle = display.handle();
        let client = handle
            .insert_client(socket, Arc::new(()))
            .expect("test client");
        let offer = client
            .create_resource::<WlDataOffer, _, Handler>(&handle, 3, ())
            .expect("data offer");
        // `receive` is request 1: header, string length with its NUL, string
        let words = [offer.id().protocol_id(), 16 << 16 | 1, 4];
        let mut message = words.map(u32::to_ne_bytes).concat();
        message.extend(b"a/b\0");
        sendmsg::<()>(
            peer.as_raw_fd(),
            &[IoSlice::new(&message)],
            &[ControlMessage::ScmRights(&[file.as_raw_fd()])],
            MsgFlags::empty(),
            None,
        )
        .expect("request sent");
        let mut state = Handler::default();
        display
            .dispatch_clients(&mut state)
            .expect("client request");
        state.0.expect("a file for the handler").into()
    }

    #[test]
    fn a_pipe_reaches_the_handler_unchanged() {
        let (mut reader, writer) = std::io::pipe().expect("pipe");
        let mut file = handled(&writer);
        drop(writer);
        file.write_all(b"text").expect("the client's pipe");
        let mut text = [0; 4];
        reader.read_exact(&mut text).expect("clipboard data");
        assert_eq!(&text, b"text");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_that_could_stall_never_reaches_the_handler() {
        let mut file = handled(&File::open("/proc/self/status").expect("a file on procfs"));
        let error = file.write_all(b"text").expect_err("nobody reads it");
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    }
}
