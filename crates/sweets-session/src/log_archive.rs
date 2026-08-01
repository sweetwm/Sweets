use std::{
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use rustix::fs::{Mode, OFlags};

use crate::{environment, timestamp::Timestamp};

const RETAINED_SESSION_LOGS: usize = 10;

pub(crate) struct SessionLog {
    path: PathBuf,
    file: File,
}

impl SessionLog {
    pub(crate) fn open() -> Result<Self, String> {
        if let Some(path) = environment::nonempty_env("SWEETS_SESSION_LOG").map(PathBuf::from) {
            return Self::open_override(path);
        }
        Self::open_managed()
    }

    fn open_override(path: PathBuf) -> Result<Self, String> {
        require_absolute(&path, "log path")?;
        let parent = path
            .parent()
            .ok_or_else(|| format!("cannot choose log directory for {}", path.display()))?;
        fs::create_dir_all(parent)
            .map_err(|_| format!("cannot create log directory: {}", parent.display()))?;
        reject_non_regular(&path)?;
        let file = open_log_file(&path, false)
            .map_err(|_| format!("cannot create log file: {}", path.display()))?;
        Ok(Self { path, file })
    }

    fn open_managed() -> Result<Self, String> {
        let state_base = resolve_state_base()?;
        require_absolute(&state_base, "state path")?;
        let state_dir = state_base.join("sweets");
        let sessions_dir = state_dir.join("sessions");
        ensure_private_directory(&state_dir, "log state path is not a real directory")?;
        ensure_private_directory(&sessions_dir, "cannot create log directory")?;

        let timestamp = Timestamp::now()?;
        let session_name = format!("sweets-{}-{}.log", timestamp.filename, std::process::id());
        let path = sessions_dir.join(&session_name);
        let file = open_log_file(&path, true)
            .map_err(|_| format!("cannot create log file: {}", path.display()))?;
        let mut log = Self { path, file };
        log.publish_current(&state_dir, &session_name, &timestamp.filename);
        log.prune(&sessions_dir, &session_name);
        Ok(log)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn try_clone(&self) -> io::Result<File> {
        self.file.try_clone()
    }

    pub(crate) fn log(&mut self, message: &str) {
        let timestamp = Timestamp::now()
            .map(|timestamp| timestamp.readable)
            .unwrap_or_else(|_| String::from("unknown-time"));
        let _ = writeln!(self.file, "{timestamp} {message}");
    }

    pub(crate) fn warn(&mut self, message: &str) {
        self.log(&format!("WARN {message}"));
        eprintln!("sweets-session: {message}");
    }

    pub(crate) fn error(&mut self, message: &str) {
        self.log(&format!("ERROR {message}"));
    }

    fn publish_current(&mut self, state_dir: &Path, session_name: &str, timestamp: &str) {
        let link_path = state_dir.join("sweets.log");
        match fs::symlink_metadata(&link_path) {
            Ok(metadata) if !metadata.file_type().is_symlink() => {
                self.warn(&format!(
                    "cannot replace non-symlink log alias: {}",
                    link_path.display()
                ));
                return;
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => {
                self.warn(&format!(
                    "cannot inspect current log alias: {}",
                    link_path.display()
                ));
                return;
            }
        }

        let temporary = state_dir.join(format!(".sweets.log.{timestamp}-{}", std::process::id()));
        let target = Path::new("sessions").join(session_name);
        if let Err(error) = std::os::unix::fs::symlink(&target, &temporary) {
            self.warn(&format!(
                "cannot create temporary log alias {}: {error}",
                temporary.display()
            ));
            return;
        }
        if let Err(error) = fs::rename(&temporary, &link_path) {
            self.warn(&format!(
                "cannot publish current log alias {}: {error}",
                link_path.display()
            ));
            let _ = fs::remove_file(temporary);
        }
    }

    fn prune(&mut self, sessions_dir: &Path, current_name: &str) {
        let Ok(entries) = fs::read_dir(sessions_dir) else {
            return;
        };
        let mut names = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| managed_session_log_name(name))
            .collect::<Vec<_>>();
        names.sort_unstable_by(|left, right| right.cmp(left));

        let mut retained_old = 0;
        for name in names {
            if name == current_name {
                continue;
            }
            retained_old += 1;
            if retained_old < RETAINED_SESSION_LOGS {
                continue;
            }
            let expired = sessions_dir.join(&name);
            if fs::remove_file(&expired).is_err() {
                self.warn(&format!(
                    "cannot remove expired session log: {}",
                    expired.display()
                ));
            }
        }
    }
}

fn resolve_state_base() -> Result<PathBuf, String> {
    if let Some(path) = environment::nonempty_env("XDG_STATE_HOME") {
        return Ok(PathBuf::from(path));
    }
    if let Some(home) = environment::nonempty_env("HOME") {
        return Ok(PathBuf::from(home).join(".local/state"));
    }
    if let Some(runtime_dir) = environment::nonempty_env("XDG_RUNTIME_DIR") {
        return Ok(PathBuf::from(runtime_dir));
    }
    Err(String::from("cannot choose a private state directory"))
}

fn require_absolute(path: &Path, description: &str) -> Result<(), String> {
    if path.is_absolute() {
        Ok(())
    } else {
        Err(format!(
            "{description} must be absolute: {}",
            path.display()
        ))
    }
}

fn ensure_private_directory(path: &Path, failure: &str) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|_| format!("{failure}: {}", path.display()))?;
    let metadata =
        fs::symlink_metadata(path).map_err(|_| format!("{failure}: {}", path.display()))?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
        return Err(format!("{failure}: {}", path.display()));
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|_| format!("cannot secure log directory: {}", path.display()))
}

fn reject_non_regular(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.file_type().is_file() => {
            Err(format!(
                "log path is not a regular file: {}",
                path.display()
            ))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(format!("cannot inspect log path: {}", path.display())),
    }
}

fn open_log_file(path: &Path, exclusive: bool) -> io::Result<File> {
    let mut flags = OFlags::WRONLY
        | OFlags::CREATE
        | OFlags::APPEND
        | OFlags::CLOEXEC
        | OFlags::NOFOLLOW
        | OFlags::NONBLOCK;
    if exclusive {
        flags |= OFlags::EXCL;
    }
    let descriptor = rustix::fs::open(path, flags, Mode::from(0o600))?;
    let metadata = rustix::fs::fstat(&descriptor)?;
    if !rustix::fs::FileType::from_raw_mode(metadata.st_mode).is_file() {
        return Err(io::Error::other("session log is not a regular file"));
    }
    rustix::fs::fchmod(&descriptor, Mode::from(0o600))?;
    Ok(File::from(descriptor))
}

fn managed_session_log_name(name: &str) -> bool {
    let Some(stem) = name
        .strip_prefix("sweets-")
        .and_then(|name| name.strip_suffix(".log"))
    else {
        return false;
    };
    let Some((timestamp, pid)) = stem.rsplit_once('-') else {
        return false;
    };
    if pid.is_empty() || pid.len() > 10 || !pid.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    valid_timestamp(timestamp)
}

fn valid_timestamp(timestamp: &str) -> bool {
    let bytes = timestamp.as_bytes();
    let shape_matches = match bytes.len() {
        16 => bytes[8] == b'T' && bytes[15] == b'Z',
        26 => bytes[8] == b'T' && bytes[15] == b'.' && bytes[25] == b'Z',
        _ => false,
    };
    shape_matches
        && bytes
            .iter()
            .enumerate()
            .filter(|(index, _)| !matches!(*index, 8 | 15 | 25))
            .all(|(_, byte)| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::managed_session_log_name;

    #[test]
    fn recognizes_only_managed_archive_names() {
        assert!(managed_session_log_name(
            "sweets-20260801T123456.123456789Z-42.log"
        ));
        assert!(managed_session_log_name("sweets-20260801T123456Z-42.log"));
        assert!(!managed_session_log_name(
            "sweets-not-a-managed-session.log"
        ));
        assert!(!managed_session_log_name(
            "sweets-20260801T123456.123456789Z-owner.log"
        ));
    }
}
