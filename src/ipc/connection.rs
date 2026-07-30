use std::{
    cell::RefCell,
    io::{self, Read},
    os::{
        fd::{AsFd, AsRawFd, BorrowedFd},
        unix::net::UnixStream,
    },
    rc::Rc,
};

use calloop::RegistrationToken;
use nix::{
    errno::Errno,
    sys::socket::{MsgFlags, send},
};
use sweets_ipc::{ErrorCode, FrameDecoder, IpcError, Request, Response, encode_response};

const READ_BYTES_PER_WAKE: usize = 16 * 1024;

pub(crate) struct IpcConnection {
    stream: UnixStream,
    decoder: RefCell<FrameDecoder>,
    id: u64,
    deadline: Rc<RefCell<Option<RegistrationToken>>>,
}

impl IpcConnection {
    pub(super) fn new(
        stream: UnixStream,
        id: u64,
        deadline: Rc<RefCell<Option<RegistrationToken>>>,
    ) -> Self {
        Self {
            stream,
            decoder: RefCell::new(FrameDecoder::new()),
            id,
            deadline,
        }
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn take_deadline(&self) -> Option<RegistrationToken> {
        self.deadline.borrow_mut().take()
    }

    pub(crate) fn read_request(&self) -> ConnectionRead {
        let mut input = [0_u8; READ_BYTES_PER_WAKE];
        match (&self.stream).read(&mut input) {
            Ok(0) => ConnectionRead::Invalid("request ended before a newline-delimited frame"),
            Ok(read) => match self.decoder.borrow_mut().push(&input[..read]) {
                Ok(Some(request)) => ConnectionRead::Request(request),
                Ok(None) => ConnectionRead::Pending,
                Err(error) => ConnectionRead::InvalidOwned(error.to_string()),
            },
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => ConnectionRead::Pending,
            Err(error) => ConnectionRead::InvalidOwned(format!("request read failed: {error}")),
        }
    }

    pub(crate) fn send_response(&self, response: &Response) -> io::Result<()> {
        let encoded = encode_response(response)
            .or_else(|_| {
                encode_response(&Response::error(
                    response.id,
                    IpcError::new(
                        ErrorCode::LimitExceeded,
                        "response exceeds the IPC size limit",
                    ),
                ))
            })
            .map_err(io::Error::other)?;
        let mut written = 0;
        while written < encoded.len() {
            match send(
                self.stream.as_raw_fd(),
                &encoded[written..],
                MsgFlags::MSG_DONTWAIT | MsgFlags::MSG_NOSIGNAL,
            ) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "IPC peer stopped reading",
                    ));
                }
                Ok(count) => written += count,
                Err(Errno::EINTR) => {}
                Err(Errno::EAGAIN) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "IPC peer is not reading its response",
                    ));
                }
                Err(error) => return Err(io::Error::from_raw_os_error(error as i32)),
            }
        }
        Ok(())
    }
}

impl AsFd for IpcConnection {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

pub(crate) enum ConnectionRead {
    Pending,
    Request(Request),
    Invalid(&'static str),
    InvalidOwned(String),
}
