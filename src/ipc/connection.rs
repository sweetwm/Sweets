use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    io::{self, Read},
    os::{
        fd::{AsFd, AsRawFd, BorrowedFd},
        unix::net::UnixStream,
    },
    rc::Rc,
    sync::Arc,
};

use calloop::RegistrationToken;
use nix::{
    errno::Errno,
    sys::socket::{MsgFlags, send},
};
use sweets_ipc::{
    ErrorCode, EventFilter, FrameDecoder, IpcError, MAX_SUBSCRIBER_QUEUE_BYTES, Request, Response,
    encode_response,
};

const READ_BYTES_PER_WAKE: usize = 16 * 1024;

pub(crate) struct IpcConnection {
    interactive: Cell<bool>,
    stream: UnixStream,
    decoder: RefCell<FrameDecoder>,
    id: u64,
    deadline: Rc<RefCell<Option<RegistrationToken>>>,
    subscription: RefCell<Option<Vec<EventFilter>>>,
    output: RefCell<OutputQueue>,
}

impl IpcConnection {
    pub(super) fn new(
        stream: UnixStream,
        id: u64,
        deadline: Rc<RefCell<Option<RegistrationToken>>>,
    ) -> Self {
        Self {
            interactive: Cell::new(false),
            stream,
            decoder: RefCell::new(FrameDecoder::new()),
            id,
            deadline,
            subscription: RefCell::new(None),
            output: RefCell::new(OutputQueue::default()),
        }
    }

    pub(crate) fn begin_interactive(&self) {
        self.interactive.set(true);
    }

    pub(crate) fn is_interactive(&self) -> bool {
        self.interactive.get()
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
            Ok(0) if self.is_subscribed() => ConnectionRead::Closed,
            Ok(0) => ConnectionRead::Invalid("request ended before a newline-delimited frame"),
            Ok(_) if self.is_subscribed() => {
                ConnectionRead::Invalid("subscriber sent data after its subscription request")
            }
            Ok(read) => match self.decoder.borrow_mut().push(&input[..read]) {
                Ok(Some(request)) => ConnectionRead::Request(request),
                Ok(None) => ConnectionRead::Pending,
                Err(error) => ConnectionRead::InvalidOwned(error.to_string()),
            },
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => ConnectionRead::Pending,
            Err(error) => ConnectionRead::InvalidOwned(format!("request read failed: {error}")),
        }
    }

    /// sends what the socket accepts now and keeps the rest for [`Self::flush_output`]
    pub(crate) fn send_response(&self, response: &Response) -> io::Result<()> {
        let frame = Arc::from(response_bytes(response)?);
        self.output.borrow_mut().response = Some(PendingFrame { frame, offset: 0 });
        self.flush_output()
    }

    pub(crate) fn has_pending_response(&self) -> bool {
        self.output.borrow().response.is_some()
    }

    pub(crate) fn subscribe(&self, filters: Vec<EventFilter>) {
        *self.subscription.borrow_mut() = Some(filters);
    }

    pub(crate) fn is_subscribed(&self) -> bool {
        self.subscription.borrow().is_some()
    }

    pub(crate) fn matches(&self, filter: EventFilter) -> bool {
        self.subscription
            .borrow()
            .as_ref()
            .is_some_and(|filters| filters.contains(&filter))
    }

    pub(crate) fn enqueue_event(&self, frame: Arc<[u8]>) -> io::Result<()> {
        self.output.borrow_mut().enqueue(frame)
    }

    pub(crate) fn flush_output(&self) -> io::Result<()> {
        self.output.borrow_mut().flush(self.stream.as_raw_fd())
    }

    pub(crate) fn has_pending_output(&self) -> bool {
        let output = self.output.borrow();
        output.response.is_some() || !output.frames.is_empty()
    }
}

fn response_bytes(response: &Response) -> io::Result<Vec<u8>> {
    encode_response(response)
        .or_else(|_| {
            encode_response(&Response::error(
                response.id,
                IpcError::new(
                    ErrorCode::LimitExceeded,
                    "response exceeds the IPC size limit",
                ),
            ))
        })
        .map_err(io::Error::other)
}

impl AsFd for IpcConnection {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

pub(crate) enum ConnectionRead {
    Pending,
    Request(Request),
    Closed,
    Invalid(&'static str),
    InvalidOwned(String),
}

#[derive(Default)]
struct OutputQueue {
    /// one reply of at most `MAX_RESPONSE_BYTES`, sent before any event and
    /// outside the subscriber queue limit
    response: Option<PendingFrame>,
    frames: VecDeque<PendingFrame>,
    bytes: usize,
}

impl OutputQueue {
    fn enqueue(&mut self, frame: Arc<[u8]>) -> io::Result<()> {
        let queued = self
            .bytes
            .checked_add(frame.len())
            .filter(|bytes| *bytes <= MAX_SUBSCRIBER_QUEUE_BYTES)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::OutOfMemory,
                    "subscriber exceeded its output queue limit",
                )
            })?;
        self.bytes = queued;
        self.frames.push_back(PendingFrame { frame, offset: 0 });
        Ok(())
    }

    fn flush(&mut self, fd: std::os::fd::RawFd) -> io::Result<()> {
        while let Some(pending) = &mut self.response {
            if pending.send(fd)? == 0 {
                return Ok(());
            }
            if pending.is_sent() {
                self.response = None;
            }
        }
        while let Some(pending) = self.frames.front_mut() {
            let written = pending.send(fd)?;
            if written == 0 {
                return Ok(());
            }
            self.bytes = self.bytes.saturating_sub(written);
            if pending.is_sent() {
                self.frames.pop_front();
            }
        }
        Ok(())
    }
}

struct PendingFrame {
    frame: Arc<[u8]>,
    offset: usize,
}

impl PendingFrame {
    fn send(&mut self, fd: std::os::fd::RawFd) -> io::Result<usize> {
        let written = send_bytes(fd, &self.frame[self.offset..])?;
        self.offset += written;
        Ok(written)
    }

    fn is_sent(&self) -> bool {
        self.offset == self.frame.len()
    }
}

fn send_bytes(fd: std::os::fd::RawFd, bytes: &[u8]) -> io::Result<usize> {
    loop {
        match send(fd, bytes, MsgFlags::MSG_DONTWAIT | MsgFlags::MSG_NOSIGNAL) {
            Ok(0) if !bytes.is_empty() => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "IPC peer stopped reading",
                ));
            }
            Ok(written) => return Ok(written),
            Err(Errno::EINTR) => {}
            Err(Errno::EAGAIN) => return Ok(0),
            Err(error) => return Err(io::Error::from_raw_os_error(error as i32)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, io::Read, os::unix::net::UnixStream, rc::Rc, sync::Arc};

    use sweets_ipc::{
        ErrorCode, IpcError, LayoutKind, MasterPosition, Outcome, OutputId, Response, ResponseData,
        WorkspaceId, WorkspaceSnapshot, decode_response,
    };

    use super::{IpcConnection, response_bytes};

    #[test]
    fn subscriber_queue_rejects_unbounded_output() {
        let (stream, _peer) = UnixStream::pair()
            .unwrap_or_else(|error| panic!("socket pair must be created: {error}"));
        let connection = IpcConnection::new(stream, 1, Rc::new(RefCell::new(None)));
        let half = sweets_ipc::MAX_SUBSCRIBER_QUEUE_BYTES / 2;
        connection
            .enqueue_event(Arc::from(vec![0_u8; half]))
            .unwrap_or_else(|error| panic!("first bounded frame must queue: {error}"));
        connection
            .enqueue_event(Arc::from(vec![0_u8; half]))
            .unwrap_or_else(|error| panic!("second bounded frame must queue: {error}"));
        assert!(connection.enqueue_event(Arc::from([0_u8])).is_err());
    }

    #[test]
    fn slow_reader_receives_a_whole_reply_before_queued_events() {
        let (stream, mut peer) = UnixStream::pair().expect("socket pair");
        let connection = IpcConnection::new(stream, 1, Rc::new(RefCell::new(None)));
        let padded = |padding| {
            Response::error(
                7,
                IpcError::new(ErrorCode::LimitExceeded, "x".repeat(padding)),
            )
        };
        let empty = response_bytes(&padded(0)).expect("frame").len();
        let response = padded(sweets_ipc::MAX_RESPONSE_BYTES - empty);
        let expected = response_bytes(&response).expect("frame");
        assert_eq!(expected.len(), sweets_ipc::MAX_RESPONSE_BYTES);

        connection.send_response(&response).expect("reply starts");
        assert!(connection.has_pending_response());
        let event = Arc::from(vec![b'e'; sweets_ipc::MAX_SUBSCRIBER_QUEUE_BYTES]);
        connection
            .enqueue_event(event)
            .expect("the reply does not use the event budget");

        let mut received = Vec::new();
        let mut chunk = [0_u8; 4096];
        let total = expected.len() + sweets_ipc::MAX_SUBSCRIBER_QUEUE_BYTES;
        while received.len() < total {
            let read = peer.read(&mut chunk).expect("peer reads");
            received.extend_from_slice(&chunk[..read]);
            connection.flush_output().expect("output drains");
        }
        assert!(!connection.has_pending_output());
        assert!(received.starts_with(&expected));
        assert!(received[expected.len()..].iter().all(|byte| *byte == b'e'));
    }

    #[test]
    fn oversized_plural_membership_returns_a_typed_limit_error() {
        let workspaces = (0..sweets_ipc::MAX_WORKSPACES)
            .map(|_| WorkspaceSnapshot {
                id: WorkspaceId(1),
                output: Some(OutputId("\0".repeat(sweets_ipc::MAX_STRING_BYTES))),
                active: false,
                name: "x".repeat(32),
                urgent: false,
                layout: LayoutKind::Tile,
                master_position: MasterPosition::Left,
                open_as_floating: false,
                windows: Vec::new(),
            })
            .collect();
        let encoded = response_bytes(&Response::success(39, ResponseData::Workspaces(workspaces)))
            .expect("typed limit response must fit");
        let response = decode_response(&encoded).expect("typed response decodes");
        assert!(matches!(
            response.outcome,
            Outcome::Error(error) if error.code == ErrorCode::LimitExceeded
        ));
    }
}
