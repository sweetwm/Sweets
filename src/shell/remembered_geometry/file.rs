use std::{
    ffi::OsString,
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
};

use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use super::store::Entry;

const FORMAT_VERSION: u32 = 1;
const FILE_BYTES: u64 = 64 * 1024;
const FILE_NAME: &str = "window-geometry.json";

#[derive(Serialize)]
struct StateFile<'a> {
    version: u32,
    entries: &'a [Entry],
}

#[derive(Deserialize)]
struct LoadedFile {
    version: u32,
    entries: Vec<serde_json::Value>,
}

#[derive(Debug, PartialEq)]
pub(super) enum LoadError {
    TooLarge,
    Malformed,
    UnknownVersion(u32),
}

/// `$XDG_STATE_HOME/sweets/window-geometry.json`, or under `~/.local/state`
pub(crate) fn state_path() -> Option<PathBuf> {
    let absolute = |value: Option<OsString>| {
        value
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    absolute(std::env::var_os("XDG_STATE_HOME"))
        .or_else(|| absolute(std::env::var_os("HOME")).map(|home| home.join(".local/state")))
        .map(|base| base.join("sweets").join(FILE_NAME))
}

/// reads the state file once at startup; any failure is an empty memory
pub(crate) fn load(path: &Path) -> Vec<Entry> {
    let bytes = match crate::regular_file::read(path, FILE_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            debug!(path = %path.display(), "no remembered window geometry yet");
            return Vec::new();
        }
        Err(error) => {
            warn!(path = %path.display(), %error, "cannot read remembered window geometry");
            return Vec::new();
        }
    };
    match parse(&bytes) {
        Ok((entries, skipped)) => {
            if skipped > 0 {
                warn!(path = %path.display(), skipped, "skipped invalid remembered window geometry entries");
            }
            info!(path = %path.display(), entries = entries.len(), "loaded remembered window geometry");
            entries
        }
        Err(error) => {
            warn!(path = %path.display(), ?error, "ignoring remembered window geometry file");
            Vec::new()
        }
    }
}

/// valid entries and the number of entries skipped
pub(super) fn parse(bytes: &[u8]) -> Result<(Vec<Entry>, usize), LoadError> {
    if bytes.len() as u64 > FILE_BYTES {
        return Err(LoadError::TooLarge);
    }
    let file: LoadedFile = serde_json::from_slice(bytes).map_err(|_| LoadError::Malformed)?;
    if file.version != FORMAT_VERSION {
        return Err(LoadError::UnknownVersion(file.version));
    }
    let total = file.entries.len();
    let entries: Vec<Entry> = file
        .entries
        .into_iter()
        .filter_map(|value| serde_json::from_value::<Entry>(value).ok())
        .filter(Entry::is_valid)
        .collect();
    let skipped = total - entries.len();
    Ok((entries, skipped))
}

/// writes snapshots off the event loop, keeping only the newest pending one
pub(crate) struct GeometryWriter {
    pending: Arc<Mutex<Option<Vec<Entry>>>>,
    wake: Option<SyncSender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl GeometryWriter {
    pub(crate) fn start(path: PathBuf) -> io::Result<Self> {
        let pending = Arc::new(Mutex::new(None));
        let (wake, woken) = mpsc::sync_channel(1);
        let worker_pending = Arc::clone(&pending);
        let thread = thread::Builder::new()
            .name("sweets-geometry".to_owned())
            .spawn(move || worker_loop(&path, &woken, &worker_pending))?;
        Ok(Self {
            pending,
            wake: Some(wake),
            thread: Some(thread),
        })
    }

    pub(crate) fn submit(&self, entries: Vec<Entry>) {
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = Some(entries);
        let Some(wake) = &self.wake else {
            return;
        };
        match wake.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) => {}
            Err(TrySendError::Disconnected(())) => {
                warn!("remembered window geometry writer stopped");
            }
        }
    }

    /// tells the worker to stop and hands over its thread to wait for.
    /// It writes the last snapshot before it ends
    pub(crate) fn stop(&mut self) -> Option<JoinHandle<()>> {
        self.wake.take();
        self.thread.take()
    }
}

impl Drop for GeometryWriter {
    fn drop(&mut self) {
        crate::worker::join_all([self.stop()], crate::worker::STOP_LIMIT);
    }
}

fn worker_loop(path: &Path, woken: &Receiver<()>, pending: &Mutex<Option<Vec<Entry>>>) {
    while woken.recv().is_ok() {
        let entries = pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(entries) = entries {
            match write(path, &entries) {
                Ok(()) => debug!(entries = entries.len(), "saved remembered window geometry"),
                Err(error) => {
                    warn!(path = %path.display(), %error, "cannot save remembered window geometry");
                }
            }
        }
    }
}

fn write(path: &Path, entries: &[Entry]) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "state path has no parent"))?;
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)?;
    let encoded = serde_json::to_vec(&StateFile {
        version: FORMAT_VERSION,
        entries,
    })
    .map_err(io::Error::other)?;
    let temporary = directory.join(format!(".{FILE_NAME}.{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    let result = file
        .write_all(&encoded)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        // its name holds this process ID, so no later session would replace it
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{FILE_NAME, LoadError, parse, write};

    #[test]
    fn a_failed_save_leaves_no_staging_file() {
        let root = std::env::temp_dir().join(format!("sweets-geometry-{}", std::process::id()));
        let target = root.join(FILE_NAME);
        std::fs::create_dir_all(&target).expect("a directory blocks the rename");
        let result = write(&target, &[]);
        let left = std::fs::read_dir(&root).map(Iterator::count);
        std::fs::remove_dir_all(&root).expect("test directory is removable");
        assert!(result.is_err());
        assert_eq!(left.expect("test directory is readable"), 1);
    }

    #[test]
    fn untrusted_state_file_keeps_only_valid_entries() {
        let good = r#"{"app":"foot","output":"edid:A/B/C","x":10,"y":20,"width":300,"height":200}"#;
        let source = format!(
            r#"{{"version":1,"entries":[{good},
                {{"app":"","output":"o","x":0,"y":0,"width":1,"height":1}},
                {{"app":"a","output":"o","x":-5,"y":0,"width":1,"height":1}},
                {{"app":"a","output":"o","x":0,"y":0,"width":0,"height":1}},
                {{"app":"a","output":"o","x":0,"y":0,"width":99999,"height":1}},
                {{"app":"a","output":"o","x":0,"y":0,"width":1,"height":1,"extra":1}},
                "not an entry"]}}"#
        );
        let (entries, skipped) = parse(source.as_bytes()).expect("the file parses");
        assert_eq!(entries.len(), 1);
        assert_eq!(skipped, 6);
        assert_eq!(
            parse(br#"{"version":2,"entries":[]}"#),
            Err(LoadError::UnknownVersion(2))
        );
        assert_eq!(parse(b"{"), Err(LoadError::Malformed));
        let oversized = vec![b' '; 64 * 1024 + 1];
        assert_eq!(parse(&oversized), Err(LoadError::TooLarge));
    }
}
