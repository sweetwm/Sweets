use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, Metadata},
    io,
    net::Shutdown,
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

use calloop::{LoopHandle, RegistrationToken};
use rustix::fs::{FlockOperation, flock};
use smithay::reexports::wayland_server::ListeningSocket;
use tracing::{debug, info, warn};

use crate::{ipc::IpcServer, protocol::ConnectionData};

use super::{
    ResultContext, RuntimeError, State,
    listener::{accept_unix, client_room, register_listener},
};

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
        let registration = register_listener(
            handle,
            "wayland",
            socket,
            |socket| client_room().and_then(|()| accept_unix(&socket.listener)),
            accept_client,
        );
        (name, registration)
    } else {
        // wayland-0 is left out: a client without a display name could pick the wrong compositor
        let socket = ListeningSocket::bind_auto("wayland", 1..33)
            .context("creating an automatically named Wayland socket")?;
        let name = socket
            .socket_name()
            .expect("an automatic socket has a name")
            .to_os_string();
        info!(?name, "created Wayland socket");
        let registration = register_listener(
            handle,
            "wayland",
            socket,
            |socket| client_room().and_then(|()| socket.accept()),
            accept_client,
        );
        (name, registration)
    };
    Ok((
        name,
        registration.context("registering the Wayland listening socket")?,
    ))
}

fn accept_client(stream: UnixStream, state: &mut State) {
    let connection_data = state.new_connection_data(&stream);
    match insert_client(state, stream, connection_data) {
        Ok(()) => debug!("accepted Wayland client"),
        Err(error) => warn!(%error, "failed to register Wayland client"),
    }
}

/// registers an accepted client, or disconnects it when that fails.
/// `wayland-backend` neither closes nor returns the socket of a client `libwayland` refuses,
/// which would leave the client waiting for an answer until logout
pub(super) fn insert_client(
    state: &mut State,
    stream: UnixStream,
    data: ConnectionData,
) -> io::Result<()> {
    let peer = stream.try_clone()?;
    // registering takes one more descriptor. Without one, fail while `stream` still closes itself
    drop(stream.try_clone()?);
    state
        .display_handle
        .insert_client(stream, Arc::new(data))
        .map(drop)
        .inspect_err(|_| {
            // the abandoned descriptor stays open, but its client sees the end
            let _ = peer.shutdown(Shutdown::Both);
        })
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
