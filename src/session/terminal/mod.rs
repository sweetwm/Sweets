use std::{
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, SyncSender},
    thread::{self, JoinHandle},
};

use calloop::channel;
use nix::unistd::{AccessFlags, access};
use tracing::{debug, warn};

mod query;
#[cfg(test)]
mod tests;

const WAYLAND_TERMINALS: &[(&str, &[&str])] = &[
    ("foot", &[]),
    ("kitty", &[]),
    ("alacritty", &[]),
    ("ghostty", &[]),
    ("wezterm", &["start"]),
    ("rio", &[]),
    ("konsole", &[]),
    ("kgx", &[]),
    ("gnome-terminal", &[]),
    ("xfce4-terminal", &[]),
    ("tilix", &[]),
];
const X11_TERMINALS: &[(&str, &[&str])] =
    &[("xterm", &[]), ("uxterm", &[]), ("urxvt", &[]), ("st", &[])];

pub(crate) struct TerminalRequest {
    pub(crate) query: Command,
    pub(crate) path: Option<OsString>,
    pub(crate) allow_x11: bool,
}

pub(crate) struct SelectedTerminal {
    pub(crate) program: PathBuf,
    pub(crate) arguments: Vec<OsString>,
}

pub(crate) struct TerminalWorker {
    requests: Option<SyncSender<TerminalRequest>>,
    thread: Option<JoinHandle<()>>,
}

impl TerminalWorker {
    pub(crate) fn start() -> io::Result<(Self, channel::Channel<Option<SelectedTerminal>>)> {
        let (requests, receiver) = mpsc::sync_channel::<TerminalRequest>(1);
        let (results, result_rx) = channel::sync_channel(1);
        let thread = thread::Builder::new()
            .name("sweets-terminal".into())
            .spawn(move || {
                while let Ok(request) = receiver.recv() {
                    if results.try_send(select(request)).is_err() {
                        break;
                    }
                }
            })?;
        Ok((
            Self {
                requests: Some(requests),
                thread: Some(thread),
            },
            result_rx,
        ))
    }

    pub(crate) fn request(&self, request: TerminalRequest) -> bool {
        self.requests
            .as_ref()
            .is_some_and(|sender| sender.try_send(request).is_ok())
    }

    pub(crate) fn shutdown(&mut self) {
        self.requests.take();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            warn!("terminal selection worker stopped after a panic");
        }
    }
}

impl Drop for TerminalWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn select(mut request: TerminalRequest) -> Option<SelectedTerminal> {
    if executable(OsStr::new("xdg-terminal-exec"), request.path.as_deref()).is_some() {
        request.query.arg("--print-cmd=\\0");
        if let Some(mut selected) = query::run(&mut request.query) {
            let x11_only = X11_TERMINALS
                .iter()
                .any(|(name, _)| selected.program.file_name() == Some(OsStr::new(name)));
            if (request.allow_x11 || !x11_only)
                && let Some(program) =
                    executable(selected.program.as_os_str(), request.path.as_deref())
            {
                selected.program = program;
                return Some(selected);
            }
        }
        debug!("terminal preference helper found no usable terminal; checking fallbacks");
    }
    fallback(request.path.take().as_deref(), request.allow_x11)
}

fn fallback(path: Option<&OsStr>, allow_x11: bool) -> Option<SelectedTerminal> {
    WAYLAND_TERMINALS
        .iter()
        .chain(X11_TERMINALS.iter().filter(|_| allow_x11))
        .find_map(|(name, arguments)| {
            Some(SelectedTerminal {
                program: executable(OsStr::new(name), path)?,
                arguments: arguments.iter().map(OsString::from).collect(),
            })
        })
}

fn executable(name: &OsStr, path: Option<&OsStr>) -> Option<PathBuf> {
    let check = |candidate: PathBuf| {
        (candidate.is_file() && access(&candidate, AccessFlags::X_OK).is_ok()).then_some(candidate)
    };
    if Path::new(name).components().count() > 1 || Path::new(name).is_absolute() {
        return check(PathBuf::from(name));
    }
    std::env::split_paths(path?).find_map(|directory| check(directory.join(name)))
}
