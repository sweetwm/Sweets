use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, Metadata},
    io,
    os::{
        fd::{AsFd, BorrowedFd},
        unix::{
            fs::{MetadataExt, OpenOptionsExt},
            net::{SocketAddr, UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::Arc,
};

use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken, generic::Generic};
use rustix::fs::{FlockOperation, flock};
use smithay::wayland::socket::ListeningSocketSource;
use tracing::{debug, info, warn};

use crate::ipc::IpcServer;

use super::{ResultContext, RuntimeError, State};

pub(super) struct NamedSocket {
    name: OsString,
    listener: UnixListener,
    _socket_path: OwnedPath,
    _lock_path: OwnedPath,
    // lock stays held until both owned paths have been removed
    _lock: File,
}

impl NamedSocket {
    pub(super) fn bind(name: &str) -> io::Result<Self> {
        let ipc_path = IpcServer::path_for_display(OsStr::new(name))?;
        let socket_path = ipc_path.with_file_name(name);
        let address = SocketAddr::from_pathname(&socket_path)
            .map_err(|error| at_path(&socket_path, error))?;
        SocketAddr::from_pathname(&ipc_path).map_err(|error| at_path(&ipc_path, error))?;

        // reserve the exact name without truncating a lock or unlinking an existing entry
        let lock_path = socket_path.with_file_name(format!("{name}.lock"));
        let lock = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&lock_path)
            .map_err(|error| at_path(&lock_path, error))?;
        flock(&lock, FlockOperation::NonBlockingLockExclusive)
            .map_err(|error| at_path(&lock_path, error.into()))?;
        let lock_path = OwnedPath::new(lock_path, &lock.metadata()?);

        let listener =
            UnixListener::bind_addr(&address).map_err(|error| at_path(&socket_path, error))?;
        let metadata = fs::symlink_metadata(&socket_path)?;
        let socket_path = OwnedPath::new(socket_path, &metadata);
        listener.set_nonblocking(true)?;

        info!(name, "created named Wayland socket");
        Ok(Self {
            name: name.into(),
            listener,
            _socket_path: socket_path,
            _lock_path: lock_path,
            _lock: lock,
        })
    }
}

impl AsFd for NamedSocket {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.listener.as_fd()
    }
}

pub(super) fn register_wayland_socket(
    handle: &LoopHandle<'static, State>,
    named: Option<NamedSocket>,
) -> Result<(OsString, RegistrationToken), RuntimeError> {
    let (name, registration) = if let Some(socket) = named {
        let name = socket.name.clone();
        let registration = handle
            .insert_source(
                Generic::new(socket, Interest::READ, Mode::Level),
                |_, socket, state| loop {
                    match socket.listener.accept() {
                        Ok((stream, _)) => accept_client(stream, state),
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            break Ok(PostAction::Continue);
                        }
                        Err(error) => break Err(error),
                    }
                },
            )
            .map_err(calloop::Error::from);
        (name, registration)
    } else {
        let socket = ListeningSocketSource::new_auto()
            .context("creating an automatically named Wayland socket")?;
        let name = socket.socket_name().to_os_string();
        let registration = handle
            .insert_source(socket, |stream, _, state| accept_client(stream, state))
            .map_err(calloop::Error::from);
        (name, registration)
    };
    Ok((
        name,
        registration.context("registering the Wayland listening socket")?,
    ))
}

fn accept_client(stream: UnixStream, state: &mut State) {
    let connection_data = state.new_connection_data(&stream);
    match state
        .display_handle
        .insert_client(stream, Arc::new(connection_data))
    {
        Ok(_) => debug!("accepted Wayland client"),
        Err(error) => warn!(%error, "failed to register Wayland client"),
    }
}

struct OwnedPath {
    path: PathBuf,
    device: u64,
    inode: u64,
}

impl OwnedPath {
    fn new(path: PathBuf, metadata: &Metadata) -> Self {
        Self {
            path,
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }
}

impl Drop for OwnedPath {
    fn drop(&mut self) {
        let same_path = fs::symlink_metadata(&self.path)
            .is_ok_and(|metadata| metadata.dev() == self.device && metadata.ino() == self.inode);
        if same_path && let Err(error) = fs::remove_file(&self.path) {
            warn!(path = %self.path.display(), %error, "failed to remove Wayland socket entry");
        }
    }
}

fn at_path(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}
