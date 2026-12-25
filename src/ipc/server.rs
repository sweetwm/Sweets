use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    env, fs, io,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use calloop::{
    Dispatcher, Interest, LoopHandle, Mode, PostAction, RegistrationToken,
    generic::Generic,
    timer::{TimeoutAction, Timer},
};
#[cfg(target_os = "linux")]
use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::unistd::geteuid;
use tracing::{debug, warn};

use crate::compositor::State;

use super::IpcConnection;
use super::{delivery::Client, events::EventTracker, replay::ReplayLog};

const MAX_CLIENTS: usize = 32;
const MAX_ACCEPTS_PER_WAKE: usize = 8;
const CLIENT_IDLE_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) struct IpcServer {
    pub(super) socket: Option<SocketGuard>,
    pub(super) listener_token: Option<RegistrationToken>,
    pub(super) clients: HashMap<u64, Client>,
    pub(super) subscribers: HashSet<u64>,
    /// one-shot clients whose reply still needs write interest
    pub(super) replying: HashSet<u64>,
    pub(super) events: EventTracker,
    pub(super) replay: ReplayLog,
    pub(crate) activity: super::activity::InputActivity,
    pub(super) activity_subscribers: HashSet<u64>,
    pub(crate) activity_timer: Option<RegistrationToken>,
    pub(crate) picker: Option<super::picker::PendingPick>,
    next_client_id: u64,
}

impl IpcServer {
    pub(crate) fn start(
        handle: &LoopHandle<'static, State>,
        display: &std::ffi::OsStr,
    ) -> io::Result<Self> {
        let path = Self::path_for_display(display)?;
        validate_runtime_directory(
            path.parent()
                .ok_or_else(|| io::Error::other("IPC socket path has no parent"))?,
        )?;
        remove_stale_socket(&path)?;
        let listener = UnixListener::bind(&path)?;
        let metadata = fs::symlink_metadata(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let guard = SocketGuard {
            path,
            device: metadata.dev(),
            inode: metadata.ino(),
        };
        let accept_handle = handle.clone();
        let listener_token = handle
            .insert_source(
                Generic::new(listener, Interest::READ, Mode::Level),
                move |_, listener, state| {
                    state.ipc.accept_ready(listener, &accept_handle);
                    Ok(PostAction::Continue)
                },
            )
            .map_err(calloop::Error::from)
            .map_err(io::Error::other)?;
        Ok(Self {
            socket: Some(guard),
            listener_token: Some(listener_token),
            clients: HashMap::new(),
            subscribers: HashSet::new(),
            replying: HashSet::new(),
            events: EventTracker::default(),
            replay: ReplayLog::default(),
            activity: super::activity::InputActivity::default(),
            activity_subscribers: HashSet::new(),
            activity_timer: None,
            picker: None,
            next_client_id: 1,
        })
    }

    pub(crate) fn path_for_display(display: &std::ffi::OsStr) -> io::Result<PathBuf> {
        let runtime = env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is unset or not absolute"))?;
        let display = display
            .to_str()
            .filter(|name| {
                !name.is_empty()
                    && *name != "."
                    && *name != ".."
                    && !name.contains('/')
                    && name.len() <= 128
            })
            .ok_or_else(|| io::Error::other("Wayland display name is unsafe for IPC discovery"))?;
        Ok(runtime.join(format!("sweets-{display}.sock")))
    }

    pub(crate) fn disabled() -> Self {
        Self {
            socket: None,
            listener_token: None,
            clients: HashMap::new(),
            subscribers: HashSet::new(),
            replying: HashSet::new(),
            events: EventTracker::default(),
            replay: ReplayLog::default(),
            activity: super::activity::InputActivity::default(),
            activity_subscribers: HashSet::new(),
            activity_timer: None,
            picker: None,
            next_client_id: 1,
        }
    }

    pub(crate) fn socket_path(&self) -> Option<&Path> {
        self.socket.as_ref().map(|socket| socket.path.as_path())
    }

    pub(crate) fn has_client(&self, id: u64) -> bool {
        self.clients.contains_key(&id)
    }

    pub(crate) fn close_client(&mut self, id: u64) {
        self.clients.remove(&id);
        self.replying.remove(&id);
        self.activity_subscribers.remove(&id);
        self.refresh_activity_interest();
        let was_subscriber = self.subscribers.remove(&id);
        if was_subscriber && self.subscribers.is_empty() {
            self.events.break_observation();
            self.replay.end();
        }
    }

    pub(crate) fn mark_subscribed(&mut self, id: u64, activity: bool, unlocked: bool) {
        self.subscribers.insert(id);
        if activity {
            self.activity_subscribers.insert(id);
            if unlocked {
                self.resume_input_activity();
            } else {
                self.pause_input_activity();
            }
        }
    }

    fn accept_ready(&mut self, listener: &UnixListener, handle: &LoopHandle<'static, State>) {
        for _ in 0..MAX_ACCEPTS_PER_WAKE {
            let (stream, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
                Err(error) => {
                    warn!(%error, "failed to accept an IPC client");
                    return;
                }
            };
            if self.clients.len() >= MAX_CLIENTS {
                warn!("rejected IPC client because the connection limit is full");
                continue;
            }
            if !peer_is_owner(&stream) {
                warn!("rejected IPC client with a different peer uid");
                continue;
            }
            if let Err(error) = stream.set_nonblocking(true) {
                warn!(%error, "failed to make IPC client nonblocking");
                continue;
            }
            if let Err(error) = self.register_client(stream, handle) {
                warn!(%error, "failed to register IPC client");
            }
        }
    }

    fn register_client(
        &mut self,
        stream: UnixStream,
        handle: &LoopHandle<'static, State>,
    ) -> io::Result<()> {
        let id = self.next_client_id;
        self.next_client_id = self.next_client_id.wrapping_add(1).max(1);
        let deadline = Rc::new(RefCell::new(None));
        let connection = IpcConnection::new(stream, id, Rc::clone(&deadline));
        let client_handle = handle.clone();
        let dispatcher = Dispatcher::new(
            Generic::new(connection, Interest::READ, Mode::Level),
            move |readiness, connection, state: &mut State| {
                state.handle_ipc_connection(readiness, connection, &client_handle)
            },
        );
        let client_token = handle
            .register_dispatcher(dispatcher.clone())
            .map_err(io::Error::other)?;
        let timeout_handle = handle.clone();
        let timer_token = match handle.insert_source(
            Timer::from_duration(CLIENT_IDLE_TIMEOUT),
            move |_, _, state| {
                timeout_handle.remove(client_token);
                state.ipc.close_client(id);
                debug!(client_id = id, "evicted IPC client at its deadline");
                TimeoutAction::Drop
            },
        ) {
            Ok(token) => token,
            Err(error) => {
                handle.remove(client_token);
                return Err(io::Error::other(calloop::Error::from(error)));
            }
        };
        *deadline.borrow_mut() = Some(timer_token);
        self.clients
            .insert(id, Client::new(client_token, dispatcher));
        debug!(client_id = id, "accepted IPC client");
        Ok(())
    }
}

fn validate_runtime_directory(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.file_type().is_dir()
        || metadata.uid() != geteuid().as_raw()
        || metadata.mode() & 0o077 != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "XDG_RUNTIME_DIR must be a real owner-only directory owned by this uid",
        ));
    }
    Ok(())
}

fn remove_stale_socket(path: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !metadata.file_type().is_socket() || metadata.uid() != geteuid().as_raw() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "IPC path exists and is not an owned socket",
        ));
    }
    match UnixStream::connect(path) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another Sweets IPC server is already listening",
        )),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) =>
        {
            fs::remove_file(path)
        }
        Err(error) => Err(error),
    }
}

#[cfg(target_os = "linux")]
fn peer_is_owner(stream: &UnixStream) -> bool {
    getsockopt(stream, PeerCredentials)
        .map(|credentials| credentials.uid() == geteuid().as_raw())
        .unwrap_or(false)
}

#[cfg(target_os = "freebsd")]
fn peer_is_owner(stream: &UnixStream) -> bool {
    nix::unistd::getpeereid(stream)
        .map(|(uid, _)| uid == geteuid())
        .unwrap_or(false)
}

pub(super) struct SocketGuard {
    path: PathBuf,
    device: u64,
    inode: u64,
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let same_socket = fs::symlink_metadata(&self.path).is_ok_and(|metadata| {
            metadata.file_type().is_socket()
                && metadata.dev() == self.device
                && metadata.ino() == self.inode
        });
        if same_socket && let Err(error) = fs::remove_file(&self.path) {
            warn!(path = %self.path.display(), %error, "failed to remove IPC socket");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::validate_runtime_directory;

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn runtime_directory_rejects_other_user_access() {
        let path = std::env::temp_dir().join(format!(
            "sweets-ipc-runtime-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)
            .unwrap_or_else(|error| panic!("test runtime directory must be created: {error}"));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
            .unwrap_or_else(|error| panic!("test permissions must be set: {error}"));
        assert!(validate_runtime_directory(&path).is_ok());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o750))
            .unwrap_or_else(|error| panic!("test permissions must be changed: {error}"));
        assert!(validate_runtime_directory(&path).is_err());
        fs::remove_dir(&path)
            .unwrap_or_else(|error| panic!("test runtime directory must be removed: {error}"));
    }
}
